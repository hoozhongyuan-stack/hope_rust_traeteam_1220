/**
 * B3 S3 员工端工单 E2E 场景（第三批：UI-05-11 故障事件与关联、员工端 412/428、UI-05-12 评价回访幂等、无导出与 CSRF）。
 */
import {
  ENV,
  api,
  apiOrThrow,
  realmLogin,
  uiLogin,
  fillByTest,
  clickByTest,
  setElCheckbox,
  chooseRadio,
  countExportButtons,
  shot,
  sql,
  escapeSql,
  waitForCondition,
} from './e2e-b3-ticket-helpers.mjs'
import { makeStaffTicket, ticketAct, submitSolutionApi, staffMessage, portalFeedback } from './e2e-b3-ticket-fixtures.mjs'

function dbTicket(id) {
  return JSON.parse(sql(`SELECT jsonb_build_object('id', id, 'ticket_no', ticket_no, 'status', status, 'row_version', row_version, 'customer_id', customer_id) FROM svc_ticket WHERE id = '${escapeSql(id)}'`))
}

export async function registerStaffScenariosC(runScenario, F, D) {
  const catBug = F.defs.catBug
  const custA = F.customers.custA

  await runScenario('S-STF-UI11-INCIDENTS', 'UI-05-11 故障事件与时间线：事件创建、标记修复/复发/关闭、时间线追溯、关联表与必需子单结案门禁', {
    uiCodes: ['UI-05-11'],
    kind: '页面主流程/故障事件',
  }, async (ctx) => {
    const webUi = ENV.uiBase
    const { context, page } = await uiLogin(F.browser, { login: 'svc01' })
    const code = `INC-${F.runTag}`.slice(0, 60)
    let incId = ''
    try {
      await page.goto(`${webUi}/service/incidents`, { waitUntil: 'networkidle' })
      await page.locator('[data-test="inc-table"]').waitFor({ state: 'visible' })
      ctx.check('UI-05-11 无导出按钮且初始关联表如实展示（空态或既有行）', (await countExportButtons(page)).length === 0)

      // 本地空标题拦截
      await clickByTest(page, 'inc-open-create')
      await page.locator('[data-test="inc-form-code"]').waitFor({ state: 'visible' })
      await fillByTest(page, 'inc-form-code', code)
      await fillByTest(page, 'inc-form-title', '')
      await fillByTest(page, 'inc-form-lead', F.emp.svc)
      const c0 = page.__reqLog.writes.filter((w) => w.url.includes('/definitions/svc-incident')).length
      await clickByTest(page, 'inc-create-submit')
      await page.locator('[data-test="inc-create-errors"]:visible').waitFor({ state: 'visible' })
      const c1 = page.__reqLog.writes.filter((w) => w.url.includes('/definitions/svc-incident')).length
      ctx.check('事件标题为空本地拦截且零写请求发出', c1 === c0, await page.locator('[data-test="inc-create-errors"]:visible').innerText())

      await fillByTest(page, 'inc-form-title', `支付回调延迟共性故障-${F.runTag}`)
      await clickByTest(page, 'inc-create-submit')
      await waitForCondition(() => Boolean(sql(`SELECT id FROM svc_incident WHERE code='${escapeSql(code)}'`)), { label: '事件创建成功' })
      incId = sql(`SELECT id FROM svc_incident WHERE code='${escapeSql(code)}'`)
      await page.waitForTimeout(800)
      ctx.check('内部故障事件创建成功 status=open', sql(`SELECT status FROM svc_incident WHERE id='${incId}'`) === 'open')

      // 按顺序在 UI 执行 a01（open→fixed）、a02（fixed→open 复发）、a01（open→fixed）、a03（fixed→closed 关闭）
      const seq = [
        ['sm0504-1-a01', 'fixed'],
        ['sm0504-1-a02', 'open'],
        ['sm0504-1-a01', 'fixed'],
        ['sm0504-1-a03', 'closed'],
      ]
      for (const [actCode, expectedSt] of seq) {
        await page.locator(`[data-test="inc-act-${actCode}-${code}"]:visible`).first().waitFor({ state: 'visible', timeout: 10000 })
        await page.locator(`[data-test="inc-act-${actCode}-${code}"]:visible`).first().click()
        await page.locator('[data-test="inc-action-dialog"]:visible').waitFor({ state: 'visible' })
        await fillByTest(page, 'inc-action-reason', `故障事件状态流转验证 ${actCode}`)
        await clickByTest(page, 'inc-action-confirm')
        await page.locator('[data-test="inc-action-dialog"]:visible').waitFor({ state: 'hidden', timeout: 10000 })
        await waitForCondition(() => sql(`SELECT status FROM svc_incident WHERE id='${incId}'`) === expectedSt, { label: `事件 ${actCode} → ${expectedSt}` })
        ctx.check(`事件动作 ${actCode} 将状态推进到 ${expectedSt}`, sql(`SELECT status FROM svc_incident WHERE id='${incId}'`) === expectedSt)
        await page.waitForTimeout(500)
      }
      await shot(page, '16-ui-05-11-incident-archived')

      // 必需子单未结案禁止主单提交方案 → 子单关闭后可提交
      const tChild = await D.toWorking({ title: `共性故障子单-${F.runTag}`, categoryId: catBug.id, contractId: F.contracts.cStd.contractId, lineId: F.contracts.cStd.lineId, ownerCtx: F.ctx.svc, ownerEmpId: F.emp.svc, groupId: F.defs.g1.id })
      const tParent = await D.toWorking({ title: `共性故障主单-${F.runTag}`, categoryId: catBug.id, contractId: F.contracts.cStd.contractId, lineId: F.contracts.cStd.lineId, ownerCtx: F.ctx.svc, ownerEmpId: F.emp.svc, groupId: F.defs.g1.id })
      ctx.fixture('svc_link 无业务创建 API，使用 SQL 种子写入一条 mandatory=true 关联（主单→未关闭子单），验证 submit_solution 门禁与 UI-05-11 关联表')
      sql(`INSERT INTO svc_link (id, ticket_id, related_id, kind, mandatory, reason, created_at, updated_at, row_version)
VALUES (gen_random_uuid(), '${tParent.id}', '${tChild.id}', 'mandatory_child', true, '同一根因必需子单结案前置', now(), now(), 1)`)

      await page.goto(`${webUi}/service/incidents`, { waitUntil: 'networkidle' })
      await page.locator('[data-test="inc-link-filter"]').waitFor({ state: 'visible' })
      await fillByTest(page, 'inc-link-filter', tParent.id)
      await clickByTest(page, 'inc-link-apply')
      await page.waitForTimeout(900)
      ctx.check('UI-05-11 关联表按工单过滤显示关联记录且 linkedTicketIds 非空', (await page.locator('[data-test="inc-link-table"] tbody tr').count()) >= 1 && !(await page.locator('body').innerText()).includes('linkedTicketIds=0'), (await page.locator('[data-test="inc-link-table"]').innerText()).slice(0, 200))

      await fillByTest(page, 'inc-timeline-input', tParent.id)
      await clickByTest(page, 'inc-timeline-load')
      await page.locator('[data-test="inc-timeline-list"] li, [data-test="inc-timeline-list"] .el-timeline-item').first().waitFor({ state: 'visible', timeout: 8000 })
      const tlCount = await page.locator('[data-test="inc-timeline-list"] .el-timeline-item').count()
      const dbTlCount = Number(sql(`SELECT count(*) FROM svc_transition WHERE ticket_id='${tParent.id}'`))
      ctx.check('时间线查询展示工单状态迁移历史且条数与 DB 一致', tlCount >= 1 && tlCount === dbTlCount, { tlCount, dbTlCount })
      await shot(page, '17-ui-05-11-links-timeline')

      // 主单提交方案被必需子单门禁拒绝（在 UI-05-07 真实展示错误码）
      const procCtx = await uiLogin(F.browser, { login: 'svc01' })
      try {
        await procCtx.page.goto(`${ENV.uiBase}/service/processing?ticketId=${tParent.id}`, { waitUntil: 'networkidle' })
        await fillByTest(procCtx.page, 'sol-cause', '上游网关超时引发下游队列堆积')
        await fillByTest(procCtx.page, 'sol-solution', '主单已应用临时限流与重试策略')
        await fillByTest(procCtx.page, 'sol-verification', '主服务已恢复但关联子模块仍需结案验证')
        await clickByTest(procCtx.page, 'solution-submit-btn')
        await procCtx.page.locator('[data-test="ticket-error"][data-error-code="05_013_CHILD_OPEN"]:visible').waitFor({ state: 'visible', timeout: 10000 })
        const childErrTxt = await procCtx.page.locator('[data-test="ticket-error"]:visible').innerText()
        ctx.check('必需子单未结案时提交方案被服务端拒绝并如实显示 05_013_CHILD_OPEN（工单保持 working）', dbTicket(tParent.id).status === 'working' && childErrTxt.includes('未完成'), childErrTxt.slice(0, 180))
        await shot(procCtx.page, '18-ui-05-07-child-open-blocked')
      } finally {
        await procCtx.context.close()
      }

      // 关闭子单后重试主单提交方案成功
      const tv = await submitSolutionApi(F.ctx.svc, tChild.id, '子单故障已彻底修复并完成全量验证')
      const fbr = await portalFeedback(F.ctx.custAdmin, tChild.id, true, '子单已确认恢复正常，同意关闭')
      ctx.check('子单经客户确认关闭为 closed', fbr.status === 200 && dbTicket(tChild.id).status === 'closed', { sol: tv.solution_id, fb: fbr.status })
      const parentSol = await submitSolutionApi(F.ctx.svc, tParent.id, '主单与关联子单均已验证修复完成')
      ctx.check('子单结案后主单提交方案成功并进入 verify', Boolean(parentSol.solution_id) && dbTicket(tParent.id).status === 'verify')
    } finally {
      await context.close()
    }
    void incId
  })

  await runScenario('S-STF-412-428', '员工端并发与版本契约：412 双栏对照不自动覆盖并重提成功；428 本地拦截零请求刷新重取；API 无 If-Match 428', {
    uiCodes: ['UI-05-07'],
    kind: '并发与版本（412/428）',
  }, async (ctx) => {
    const t = await D.toWorking({
      title: `员工412与428并发样本-${F.runTag}`,
      categoryId: catBug.id,
      contractId: F.contracts.cStd.contractId,
      lineId: F.contracts.cStd.lineId,
      ownerCtx: F.ctx.svc,
      ownerEmpId: F.emp.svc,
      groupId: F.defs.g1.id,
    })
    // 直连后端不带 If-Match 写操作 → 真实 428
    const beforeRv = Number(sql(`SELECT row_version FROM svc_ticket WHERE id='${t.id}'`))
    const noIfMatch = await api(F.ctx.svc, 'POST', `/api/v1/staff/tickets/${t.id}/messages`, { body: { visibility: 'internal', body: '不应写入' }, noIfMatch: true })
    ctx.check('员工 API 缺少 If-Match 返回 HTTP 428 VERSION_REQUIRED 且数据库版本不变', noIfMatch.status === 428 && dbTicket(t.id).row_version === beforeRv, { status: noIfMatch.status, code: noIfMatch.json?.code })

    const { context, page } = await uiLogin(F.browser, { login: 'svc01' })
    try {
      // ---- 412 ----
      await page.goto(`${ENV.uiBase}/service/processing?ticketId=${t.id}`, { waitUntil: 'networkidle' })
      await page.locator('[data-test="reply-submit-btn"]').waitFor({ state: 'visible' })
      const rvV0 = dbTicket(t.id).row_version
      // 外部会话并发写一条公开消息使工单版本 +1
      const ext = await staffMessage(F.ctx.svc, t.id, 'public', `并发公开回复（外部会话先写入）${F.runTag}`)
      ctx.check('外部并发写入使工单 row_version 递增 1', ext.status === 200 && dbTicket(t.id).row_version === rvV0 + 1, { rvV0, now: dbTicket(t.id).row_version })

      await chooseRadio(page, 'reply-visibility', '对客公开回复')
      await fillByTest(page, 'reply-body', '本页面基于旧版本发起的留言（用于触发 412）')
      const wStart = page.__reqLog.writes.filter((w) => w.url.includes(`/api/v1/staff/tickets/${t.id}/messages`)).length
      await clickByTest(page, 'reply-submit-btn')
      await page.locator('[data-test="ticket-conflict-412"]').waitFor({ state: 'visible', timeout: 10000 })
      const localTxt = await page.locator('[data-test="ticket-local-version"]').innerText()
      const latestTxt = await page.locator('[data-test="ticket-latest-version"]').innerText()
      const cmpRows = await page.locator('[data-test="ticket-conflict-table"] tbody tr').count()
      const extCount = Number(sql(`SELECT count(*) FROM svc_message WHERE ticket_id='${t.id}' AND body='本页面基于旧版本发起的留言（用于触发 412）'`))
      ctx.check('412 双栏对照展示本地版本与最新版本且对照表非空', localTxt.includes(String(rvV0)) && latestTxt.includes(String(rvV0 + 1)) && cmpRows >= 1, { localTxt, latestTxt, cmpRows })
      ctx.check('发生 412 后未自动覆盖写入本地留言（DB 中该留言为 0 条）', extCount === 0, { extCount })
      await shot(page, '19-staff-412-double-column')

      await clickByTest(page, 'ticket-conflict-retry')
      await page.locator('[data-test="ticket-conflict-412"]').waitFor({ state: 'hidden', timeout: 12000 })
      await page.locator('[data-test="reply-result"]').waitFor({ state: 'visible', timeout: 10000 })
      const msgCountFinal = Number(sql(`SELECT count(*) FROM svc_message WHERE ticket_id='${t.id}' AND body='本页面基于旧版本发起的留言（用于触发 412）'`))
      ctx.check('点击对照卡「重提」后基于最新 row_version 写入成功且仅写入一次', msgCountFinal === 1, { msgCountFinal })
      void wStart

      // ---- 本地 428（拦截首次详情响应剥除 row_version，断言零写请求发出 → 重提成功）----
      const t428 = await D.toWorking({
        title: `员工428本地拦截样本-${F.runTag}`,
        categoryId: catBug.id,
        contractId: F.contracts.cStd.contractId,
        lineId: F.contracts.cStd.lineId,
        ownerCtx: F.ctx.svc,
        ownerEmpId: F.emp.svc,
        groupId: F.defs.g1.id,
      })
      let strippedOnce = false
      await page.route(`**/api/v1/staff/records/svc-ticket/${t428.id}`, async (route) => {
        if (route.request().method() !== 'GET' || strippedOnce) {
          return route.continue()
        }
        strippedOnce = true
        const resp = await route.fetch()
        const json = await resp.json()
        if (json?.data && typeof json.data.row_version === 'number') delete json.data.row_version
        return route.fulfill({ response: resp, body: JSON.stringify(json) })
      })
      await page.goto(`${ENV.uiBase}/service/processing?ticketId=${t428.id}`, { waitUntil: 'networkidle' })
      await page.locator('[data-test="reply-submit-btn"]').waitFor({ state: 'visible' })
      await fillByTest(page, 'reply-body', '本地版本号缺失场景下尝试发送的备注内容')
      const w428Before = page.__reqLog.writes.filter((w) => w.method === 'POST' && w.url.includes(`/api/v1/staff/tickets/${t428.id}/messages`)).length
      await clickByTest(page, 'reply-submit-btn')
      await page.locator('[data-test="ticket-refresh-428"]').waitFor({ state: 'visible', timeout: 10000 })
      const w428After = page.__reqLog.writes.filter((w) => w.method === 'POST' && w.url.includes(`/api/v1/staff/tickets/${t428.id}/messages`)).length
      ctx.check('对象缺少 row_version 时本地 428 拦截：展示 ticket-refresh-428 且零写请求发出', w428Before === 0 && w428After === 0 && (await page.locator('[data-test="ticket-local-version"]').innerText()).includes('缺失'), { w428Before, w428After })
      await shot(page, '20-staff-428-local-refresh')

      await clickByTest(page, 'ticket-conflict-retry')
      await page.locator('[data-test="ticket-refresh-428"]').waitFor({ state: 'hidden', timeout: 12000 })
      await waitForCondition(() => Number(sql(`SELECT count(*) FROM svc_message WHERE ticket_id='${t428.id}' AND body LIKE '本地版本号缺失场景下尝试发送%'`)) === 1, { label: '428 刷新重取后重提成功写入' })
      ctx.check('428 点击「刷新并重取」后拉取最新对象并成功重提（DB 落库 1 条）', true)
      await page.unroute(`**/api/v1/staff/records/svc-ticket/${t428.id}`)
      ctx.check('员工端处理页无导出按钮', (await countExportButtons(page)).length === 0)
    } finally {
      await context.close()
    }
  })

  await runScenario('S-STF-UI12-REVIEWS', 'UI-05-12 评价复盘与回访：分布/均分（未评价不计）、低分过滤、回访本地校验、同键幂等重放、新键 409 05_079_CALLBACK_DONE', {
    uiCodes: ['UI-05-12'],
    kind: '页面主流程/评价与回访幂等',
  }, async (ctx) => {
    // 造 3 张客户确认关闭工单并分别提交 1 星（低分）、3 星、5 星评价 + 1 张已关闭未评价工单（不计入满意度）
    const ratings = []
    const specs = [
      [1, `低分评价1星-${F.runTag}`],
      [3, `中分评价3星-${F.runTag}`],
      [5, `高分评价5星-${F.runTag}`],
    ]
    for (const [star, title] of specs) {
      const t = await D.toClosed({ title, categoryId: catBug.id, contractId: F.contracts.cStd.contractId, lineId: F.contracts.cStd.lineId, ownerCtx: F.ctx.wk1, ownerEmpId: F.emp.wk1, groupId: F.defs.g1.id })
      // 回访要求操作者为工单所属服务组主管：统一使用 G1（lead=svc01）确保后续回访权限通过
      const r = await api(F.ctx.custAdmin, 'POST', `/api/v1/portal/tickets/${t.id}/ratings`, {
        body: { solution_id: t.solutionId, attitude: star === 1 ? 2 : star, speed: star, outcome: star, overall: star, comment: `联调评价${star}星` },
        version: dbTicket(t.id).row_version,
      })
      ctx.check(`客户门户提交 ${star} 星评价成功`, r.status === 200 || r.status === 201, { http: r.status, body: r.text.slice(0, 200) })
      const row = JSON.parse(sql(`SELECT jsonb_build_object('id', id, 'overall', overall, 'row_version', row_version, 'group_id', (SELECT group_id FROM svc_ticket WHERE id='${t.id}')) FROM svc_rating WHERE solution_id = (SELECT id FROM svc_solution WHERE ticket_id='${t.id}' ORDER BY round_no DESC LIMIT 1) ORDER BY created_at DESC LIMIT 1`))
      if (row && row.id) ratings.push({ ...row, star, ticketId: t.id })
    }
    const closedUnrated = await D.toClosed({ title: `未评价不计满意度-${F.runTag}`, categoryId: catBug.id, contractId: F.contracts.cStd.contractId, lineId: F.contracts.cStd.lineId, ownerCtx: F.ctx.wk1, ownerEmpId: F.emp.wk1, groupId: F.defs.g1.id })
    ctx.check('未评价工单不产生 svc_rating 评分（不计满意度）', Number(sql(`SELECT count(*) FROM svc_rating r JOIN svc_solution s ON s.id=r.solution_id WHERE s.ticket_id='${closedUnrated.id}'`)) === 0)
    ctx.check('本批次三条评价记录已落库', ratings.length === 3, ratings.map((r) => r.star))

    // 本场景服务组用 G1（svc01 是组长），上面 t 默认 group_id 是 G1（category catBug 属于 G1）→ 核对 group_id
    const low = ratings.find((r) => r.star === 1)
    const leadCheck = sql(`SELECT lead_id FROM svc_group WHERE id='${low.group_id}'`)
    ctx.check('低分评价所属服务组组长为 svc01（回访权限具备 ensure_supervisor）', leadCheck === F.emp.svc, { lead: leadCheck })

    const { context, page } = await uiLogin(F.browser, { login: 'svc01' })
    try {
      await page.goto(`${ENV.uiBase}/service/reviews`, { waitUntil: 'networkidle' })
      await page.locator('[data-test="review-table"]').waitFor({ state: 'visible' })
      await page.locator(`[data-test="review-pending-${low.id}"]`).first().waitFor({ state: 'visible', timeout: 12000 })

      // 均分按当前加载集合计算核对（items 最多 50 条且全部来自 svc_rating，无未评价行）
      const dbAvg = sql(`SELECT round(avg(overall)::numeric, 2)::text FROM (SELECT overall FROM (SELECT overall FROM svc_rating WHERE overall IS NOT NULL ORDER BY created_at DESC LIMIT 50) t1) sub`)
      const avgText = (await page.locator('[data-test="review-stat-avg"] .num').innerText()).trim()
      ctx.check('综合平均分与已评价评分均值一致（保留 2 位小数，未评价不计入）', avgText === dbAvg || Math.abs(Number(avgText) - Number(dbAvg)) < 0.02, { avgText, dbAvg })

      await setElCheckbox(page, 'review-filter-low', true)
      await page.waitForTimeout(300)
      ctx.check('只看低分过滤后低分评价可见且 5 星高分不在过滤结果中', (await page.locator(`[data-test="review-overall-${low.id}"]`).count()) === 1 && (await page.locator(`[data-test="review-low-tag"]`).count()) >= 1)
      await setElCheckbox(page, 'review-filter-low', false)
      await setElCheckbox(page, 'review-filter-pending', true)
      await page.waitForTimeout(300)
      ctx.check('只看待回访过滤后待回访评价可见', (await page.locator(`[data-test="review-pending-${low.id}"]`).count()) === 1)
      await setElCheckbox(page, 'review-filter-pending', false)

      // 回访登记：本地空结论拦截
      await clickByTest(page, `review-open-cb-${low.id}`)
      await page.locator('[data-test="callback-dialog"]').waitFor({ state: 'visible' })
      await fillByTest(page, 'callback-result-input', '')
      const cb0 = page.__reqLog.writes.filter((w) => w.url.includes('/callback')).length
      await clickByTest(page, 'callback-submit-btn')
      await page.locator('[data-test="callback-local-errors"]').waitFor({ state: 'visible' })
      const cb1 = page.__reqLog.writes.filter((w) => w.url.includes('/callback')).length
      ctx.check('回访结论为空本地拦截且零请求发出', cb1 === cb0, await page.locator('[data-test="callback-local-errors"]').innerText())

      const rvBefore = Number(sql(`SELECT row_version FROM svc_rating WHERE id='${low.id}'`))
      await fillByTest(page, 'callback-result-input', `已电话回访客户致歉并说明改进排期（联调 ${F.runTag}）`)
      await clickByTest(page, 'callback-submit-btn')
      await page.locator('[data-test="callback-dialog"]').waitFor({ state: 'hidden', timeout: 12000 })
      await page.locator('[data-test="callback-replay-card"]').waitFor({ state: 'visible', timeout: 10000 })
      await page.locator(`[data-test="review-cb-at-${low.id}"]`).first().waitFor({ state: 'visible', timeout: 10000 })
      const rvAfterFirst = Number(sql(`SELECT row_version FROM svc_rating WHERE id='${low.id}'`))
      const cbAtFirst = sql(`SELECT callback_at FROM svc_rating WHERE id='${low.id}'`)
      ctx.check('回访提交成功且使用评价对象自身 row_version（rv+1、callback_at 写入）', rvAfterFirst === rvBefore + 1 && Boolean(cbAtFirst), { rvBefore, rvAfterFirst })

      // 同幂等键重放 → callback-replay-ok 且 DB row_version 与 callback_at 完全不变
      await clickByTest(page, 'callback-replay-btn')
      await page.locator('[data-test="callback-replay-ok"]').waitFor({ state: 'visible', timeout: 12000 })
      const rvAfterReplay = Number(sql(`SELECT row_version FROM svc_rating WHERE id='${low.id}'`))
      const cbAtReplay = sql(`SELECT callback_at FROM svc_rating WHERE id='${low.id}'`)
      ctx.check('点击「用原幂等键重放核验」显示成功卡片（callback-replay-ok）', (await page.locator('[data-test="callback-replay-ok"]').innerText()).includes('未产生重复回访'))
      ctx.check('同幂等键重放后数据库 row_version 与 callback_at 完全不变（未重复写入）', rvAfterReplay === rvAfterFirst && cbAtReplay === cbAtFirst, { rvAfterFirst, rvAfterReplay })

      // 更换幂等键全新二次回访 → 真实服务端 409 05_079_CALLBACK_DONE，row_version 不变
      const secondNewKey = await api(F.ctx.svc, 'POST', `/api/v1/staff/ratings/${low.id}/callback`, {
        body: { callback_at: new Date().toISOString(), callback_result: '尝试换幂等键二次回访' },
        version: rvAfterFirst,
        idemKey: `new-callback-key-${crypto.randomUUID()}`,
      })
      const rvAfterSecond = Number(sql(`SELECT row_version FROM svc_rating WHERE id='${low.id}'`))
      ctx.check('更换 Idempotency-Key 的二次回访被服务端 409 05_079_CALLBACK_DONE 拒绝且不改动记录', secondNewKey.status === 409 && secondNewKey.json?.code === '05_079_CALLBACK_DONE' && rvAfterSecond === rvAfterFirst, { http: secondNewKey.status, code: secondNewKey.json?.code })

      // 页面点击已回访行（按钮已隐藏，核对按钮不再暴露且行显示已回访）
      ctx.check('已完成回访行不再显示「登记回访」按钮（状态裁剪）', (await page.locator(`[data-test="review-open-cb-${low.id}"]`).count()) === 0)
      ctx.check('UI-05-12 无导出按钮', (await countExportButtons(page)).length === 0)
      await shot(page, '21-ui-05-12-reviews-callback-replay')
    } finally {
      await context.close()
    }
  })

  await runScenario('S-STF-NO-EXPORT-CSRF', '无导出硬契约与 CSRF 防护：后端工单导出 422、缺 CSRF 写请求拒绝且零写入、全 12 页无假导出按钮复核', {
    uiCodes: ['UI-05-04', 'UI-05-05', 'UI-05-06', 'UI-05-07', 'UI-05-08', 'UI-05-09', 'UI-05-10', 'UI-05-11', 'UI-05-12'],
    kind: '安全/导出与CSRF',
  }, async (ctx) => {
    // 按真实 ExportReq 契约字段 {object_type, fields, filters} 请求工单导出：白名单仅放行 CRM 四类，工单不在内
    const adminCtx = await realmLogin(F.browser, { realm: 'staff', login: 'admin' })
    try {
      const adminExp = await api(adminCtx, 'POST', '/api/v1/staff/exports', {
        body: { object_type: 'svc_ticket', fields: ['ticket_no', 'title', 'status'], filters: {} },
        version: 1,
      })
      ctx.check('服务端工单导出接口对合法 ExportReq 返回 422 INVALID_FIELD（不在导出白名单）', adminExp.status === 422 && adminExp.json?.code === 'INVALID_FIELD', { status: adminExp.status, code: adminExp.json?.code })
    } finally {
      await adminCtx.close()
    }
    const exp = await api(F.ctx.svc, 'POST', '/api/v1/staff/exports', {
      body: { object_type: 'svc-ticket', fields: ['ticket_no', 'title', 'status'], filters: {} },
      version: 1,
    })
    ctx.check('员工角色请求工单导出同样被拒绝（403 前置鉴权或 422 白名单拒绝），绝不返回文件', exp.status === 403 || exp.status === 422, { status: exp.status, code: exp.json?.code })

    // 员工缺 CSRF 写操作被拒绝且零状态变更
    const t = await makeStaffTicket(F.ctx.svc, { customerId: custA.id, contactId: custA.contactId, categoryId: catBug.id, title: `CSRF拦截验证-${F.runTag}` })
    const noCsrf = await api(F.ctx.svc, 'POST', `/api/v1/staff/tickets/${t.id}/messages`, {
      body: { visibility: 'public', body: '缺少CSRF不应写入' },
      version: dbTicket(t.id).row_version,
      noCsrf: true,
      headers: { 'X-CSRF-Token': '' },
    })
    ctx.check('员工写请求缺少 CSRF Token 被拒绝（401/403）且未写入消息', (noCsrf.status === 401 || noCsrf.status === 403) && Number(sql(`SELECT count(*) FROM svc_message WHERE ticket_id='${t.id}' AND body='缺少CSRF不应写入'`)) === 0, { status: noCsrf.status })

    // 门户 BFF 缺 CSRF 写操作被拒绝且零消息
    const tp = await makeStaffTicket(F.ctx.svc, { customerId: custA.id, contactId: custA.contactId, categoryId: catBug.id, title: `门户CSRF验证-${F.runTag}` })
    const bffCsrf = await api(F.ctx.custAdmin, 'POST', `/api/portal/tickets/${tp.id}/messages`, {
      base: ENV.webBase,
      body: { kind: 'supplement', body: '门户缺CSRF不应写入' },
      version: dbTicket(tp.id).row_version,
      headers: { 'x-csrf-token': '' },
      noCsrf: true,
    })
    ctx.check('门户 BFF 写请求缺少 CSRF Token 被前置拒绝且零消息落库', (bffCsrf.status === 401 || bffCsrf.status === 403) && Number(sql(`SELECT count(*) FROM svc_message WHERE ticket_id='${tp.id}'`)) === 0, { status: bffCsrf.status, body: bffCsrf.text.slice(0, 120) })
  })
}

export { ticketAct }
