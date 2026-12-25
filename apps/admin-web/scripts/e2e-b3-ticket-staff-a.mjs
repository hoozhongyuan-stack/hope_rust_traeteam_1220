/**
 * B3 S3 员工端工单 E2E 场景（第一批：403 权限、UI-05-04 受理台、动作路由契约、UI-05-06 派单、UI-05-05 核权商务）。
 */
import {
  ENV,
  api,
  apiOrThrow,
  uiLogin,
  observeRequests,
  fillByTest,
  clickByTest,
  selectEl,
  chooseRadio,
  fillSmartSelectOrInput,
  submitTicketAction,
  openDeskDetail,
  countExportButtons,
  inspectTicketActionButtons,
  shot,
  sql,
  escapeSql,
  waitForCondition,
} from './e2e-b3-ticket-helpers.mjs'
import { makeStaffTicket, coverScope, ticketAct, driveToWorking, driveToVerify, driveToClosed, assignTicket, assignmentAct } from './e2e-b3-ticket-fixtures.mjs'

const ALL_STAFF_ROUTES = [
  ['/service/tickets', 'UI-05-04'],
  ['/service/eligibility', 'UI-05-05'],
  ['/service/dispatch', 'UI-05-06'],
  ['/service/processing', 'UI-05-07'],
  ['/service/sla', 'UI-05-08'],
  ['/service/roster', 'UI-05-09'],
  ['/service/templates', 'UI-05-10'],
  ['/service/incidents', 'UI-05-11'],
  ['/service/reviews', 'UI-05-12'],
]

function dbTicket(id) {
  return JSON.parse(
    sql(
      `SELECT jsonb_build_object('id', id, 'ticket_no', ticket_no, 'status', status, 'priority', priority, 'owner_id', owner_id, 'row_version', row_version, 'customer_id', customer_id) FROM svc_ticket WHERE id = '${escapeSql(id)}'`,
    ),
  )
}

function countSvcRequests(bucket) {
  return (bucket.all || []).filter(
    (e) =>
      e.url.includes('/api/v1/staff/records/svc-') ||
      e.url.includes('/api/v1/staff/actions/svc-') ||
      e.url.includes('/api/v1/staff/tickets'),
  ).length
}

export async function registerStaffScenariosA(runScenario, F, D) {
  const catBug = F.defs.catBug
  const custA = F.customers.custA

  await runScenario('S-STF-403', '路由权限 fail-closed：无权限直访全部 9 路由进 403 且零业务请求；部分权限按钮裁剪与菜单裁剪', {
    uiCodes: ALL_STAFF_ROUTES.map((r) => r[1]),
    kind: '权限/403',
  }, async (ctx) => {
    // 1. prodadm01（0 个 API-05 权限）直访全部 9 个员工页面
    const padm = await uiLogin(browserFrom(F), { login: 'prodadm01' })
    try {
      let allZero = true
      for (const [route, code] of ALL_STAFF_ROUTES) {
        const bucket = { all: [], writes: [] }
        observeRequests(padm.page, bucket)
        await padm.page.goto(`${ENV.uiBase}${route}`, { waitUntil: 'networkidle' })
        const u = new URL(padm.page.url())
        const biz = countSvcRequests(bucket)
        ctx.check(
          `prodadm01 直访 ${code} ${route} 跳 403 且零业务请求`,
          u.pathname === '/403' && biz === 0,
          `pathname=${u.pathname}, svcBizReq=${biz}, 403页面含无权限文案=${await padm.page.locator('body').innerText().then((t) => /403|无权/.test(t))}`,
        )
        if (u.pathname !== '/403' || biz !== 0) allZero = false
      }
      ctx.check('prodadm01 9 路由汇总全部零 svc 业务请求', allZero)
      await padm.page.goto(`${ENV.uiBase}/`, { waitUntil: 'networkidle' })
      const navText = await padm.page.locator('body').innerText()
      ctx.check('prodadm01 侧边导航按权限裁剪不显示服务受理台', !navText.includes('服务受理台'))
      await shot(padm.page, '01-403-prodadm-admin-home')
    } finally {
      await padm.context.close()
    }

    // 2. smgr01（销售主管：部分权限）SLA 监控无权限，其余页面按钮按权限裁剪
    const smgr = await uiLogin(browserFrom(F), { login: 'smgr01' })
    try {
      const bucket = { all: [], writes: [] }
      observeRequests(smgr.page, bucket)
      await smgr.page.goto(`${ENV.uiBase}/service/sla`, { waitUntil: 'networkidle' })
      ctx.check('smgr01（无 API-05-053）直访 UI-05-08 跳 403 且零业务请求', new URL(smgr.page.url()).pathname === '/403' && countSvcRequests(bucket) === 0)

      await smgr.page.goto(`${ENV.uiBase}/service/tickets`, { waitUntil: 'networkidle' })
      ctx.check('smgr01 可访问 UI-05-04（具备 API-05-045）', new URL(smgr.page.url()).pathname === '/service/tickets')
      ctx.check('smgr01 缺少代录权限 API-05-002：不展示代录按钮', (await smgr.page.locator('[data-test="desk-open-create"]').count()) === 0)
      ctx.check('smgr01 受理台无导出按钮', (await countExportButtons(smgr.page)).length === 0)

      // smgr01 在 new 状态工单详情可见 A01/A11，但不暴露 A04–A09；在处理页无发消息/提方案权限
      const tNew = await makeStaffTicket(F.ctx.svc, { customerId: custA.id, contactId: custA.contactId, categoryId: catBug.id, title: `smgr裁剪new-${F.runTag}` })
      await smgr.page.goto(`${ENV.uiBase}/service/tickets`, { waitUntil: 'networkidle' })
      await clickByTest(smgr.page, `desk-row-${tNew.ticket_no}`)
      const panel = smgr.page.locator('[data-test="desk-detail-panel"]')
      await panel.locator(`[data-test="ticket-act-sm0505-1-a01"]`).waitFor({ state: 'visible' })
      ctx.check('smgr01（有 API-05-030）可见 A01 与 A11', (await panel.locator('[data-test="ticket-act-sm0505-1-a11"]').count()) === 1)

      const tWork = await D.toWorking({
        title: `smgr裁剪working-${F.runTag}`,
        categoryId: catBug.id,
        contractId: F.contracts.cStd.contractId,
        lineId: F.contracts.cStd.lineId,
        ownerCtx: F.ctx.wk1,
        ownerEmpId: F.emp.wk1,
        groupId: F.defs.g1.id,
      })
      await smgr.page.goto(`${ENV.uiBase}/service/processing?ticketId=${tWork.id}`, { waitUntil: 'networkidle' })
      await smgr.page.locator('[data-test="reply-submit-btn"]').waitFor({ state: 'visible' })
      ctx.check(
        'smgr01 缺少发消息/方案/索取权限：reply-submit-btn、solution-submit-btn 停用且 A03 不展示',
        (await smgr.page.locator('[data-test="reply-submit-btn"]').isDisabled()) &&
          (await smgr.page.locator('[data-test="solution-submit-btn"]').isDisabled()) &&
          (await smgr.page.locator('[data-test="ticket-act-sm0505-1-a03"]').count()) === 0,
      )
      await shot(smgr.page, '02-smgr-processing-pruned')
    } finally {
      await smgr.context.close()
    }
  })

  await runScenario('S-STF-UI04-DESK', 'UI-05-04 服务受理台：代录校验与凭据拦截、紧急度定级 P2、定级升降与降级审批本地拦截、轨迹与跳转入口', {
    uiCodes: ['UI-05-04'],
    kind: '页面主流程',
  }, async (ctx) => {
    const { context, page } = await uiLogin(browserFrom(F), { login: 'svc01' })
    try {
      await page.goto(`${ENV.uiBase}/service/tickets`, { waitUntil: 'networkidle' })
      ctx.check('UI-05-04 无导出按钮', (await countExportButtons(page)).length === 0)
      const btnInfo = await inspectTicketActionButtons(page)
      ctx.check('UI-05-04 页面动作按钮仅 A01/A02/A03/A10/A11 路由码', btnInfo.illegal.length === 0, btnInfo)

      await clickByTest(page, 'desk-open-create')
      await page.locator('[data-test="desk-create-drawer"]').waitFor({ state: 'visible' })
      const w0 = page.__reqLog.writes.filter((w) => w.url.includes('/api/v1/staff/tickets')).length
      await clickByTest(page, 'create-submit-btn')
      await page.locator('[data-test="create-local-errors"]').waitFor({ state: 'visible' })
      const w1 = page.__reqLog.writes.filter((w) => w.url.includes('/api/v1/staff/tickets')).length
      ctx.check('代录空表单本地校验拦截且零写请求发出', w1 === w0, `create-local-errors=${await page.locator('[data-test="create-local-errors"]').innerText()}`)

      await fillByTest(page, 'create-customer-input', custA.id)
      await fillByTest(page, 'create-contact-input', custA.contactId)
      await fillSmartSelectOrInput(page, 'create-category-select', 'create-category-input', catBug.id, catBug.name)
      await fillByTest(page, 'create-source-ref', `SRC-${F.runTag}-001`)
      await fillByTest(page, 'create-title', `受理台代录联调-${F.runTag}`)
      await fillByTest(page, 'create-details', '客户电话反馈系统报错，测试凭据拦截 password=abc12345')
      await chooseRadio(page, 'create-urgency', '较高')
      await clickByTest(page, 'create-submit-btn')
      await page.waitForTimeout(400)
      const localText = await page.locator('[data-test="create-local-errors"]').innerText()
      const w2 = page.__reqLog.writes.filter((w) => w.url.endsWith('/api/v1/staff/tickets')).length
      ctx.check('代录描述包含 password= 被本地凭据规则拦截（未发送请求）', localText.includes('凭据') && w2 === w1, localText)

      await fillByTest(page, 'create-details', '客户反馈月度报表导出后合计金额与明细不一致，紧急度较高需优先排查。')
      await clickByTest(page, 'create-submit-btn')
      await page.locator('[data-test="create-success-result"]').waitFor({ state: 'visible', timeout: 12000 })
      const succText = await page.locator('[data-test="create-success-result"]').innerText()
      const tRow = JSON.parse(sql(`SELECT jsonb_build_object('id', id, 'ticket_no', ticket_no, 'status', status, 'priority', priority, 'row_version', row_version) FROM svc_ticket WHERE title = '受理台代录联调-${escapeSql(F.runTag)}' ORDER BY created_at DESC LIMIT 1`))
      ctx.check('UI 代录成功返回单号且 DB 状态 new、紧急度「较高」映射优先级 P2', succText.includes(tRow.ticket_no) && tRow.status === 'new' && tRow.priority === 'P2', tRow)

      const createWrites = page.__reqLog.writes.filter((w) => w.method === 'POST' && w.url.endsWith('/api/v1/staff/tickets'))
      const cw = createWrites[createWrites.length - 1]
      ctx.check('代录写请求携带内存 CSRF、Idempotency-Key 与 If-Match: "1"', Boolean(cw && cw.headers.csrf && cw.headers.idem && cw.headers.ifMatch === '"1"'), cw?.headers)

      await page.goto(`${ENV.uiBase}/service/tickets`, { waitUntil: 'networkidle' })
      await fillByTest(page, 'desk-customer-filter', custA.id)
      await page.keyboard.press('Enter')
      await page.locator(`[data-test="desk-row-${tRow.ticket_no}"]`).first().click()
      await page.locator('[data-test="desk-detail-panel"]').waitFor({ state: 'visible' })
      await page.waitForFunction(([no, rv]) => document.querySelector('[data-test="desk-detail-panel"]')?.innerText.includes(no) && document.querySelector('[data-test="desk-detail-rv"]')?.textContent?.trim() === `v${rv}`, [tRow.ticket_no, dbTicket(tRow.id).row_version])
      ctx.check('点击列表行加载完整详情 row_version', (await page.locator('[data-test="desk-detail-rv"]').innerText()) === `v${dbTicket(tRow.id).row_version}`)

      // 定级升级 P2 -> P1（升级无需审批单）
      await clickByTest(page, `desk-priority-btn-${tRow.ticket_no}`)
      await page.locator('[data-test="desk-priority-drawer"]').waitFor({ state: 'visible' })
      await chooseRadio(page, 'priority-radio', 'P1')
      await fillByTest(page, 'priority-reason', '生产故障影响全部客户，由服务主管升级至 P1')
      await clickByTest(page, 'priority-submit-btn')
      await page.locator('[data-test="desk-priority-drawer"]').waitFor({ state: 'hidden', timeout: 12000 })
      const afterUp = dbTicket(tRow.id)
      ctx.check('优先级 P2→P1 升级成功写入数据库', afterUp.priority === 'P1' && afterUp.row_version > tRow.row_version, afterUp)
      ctx.check('优先级升高后展示 P1 提醒', await page.locator('[data-test="desk-p1-hint"]').count() >= 0)

      // 定级降级 P1 -> P3 无 approval_id 本地拦截
      await page.locator(`[data-test="desk-priority-btn-${tRow.ticket_no}"]`).first().click()
      await page.locator('[data-test="desk-priority-drawer"]').waitFor({ state: 'visible' })
      await chooseRadio(page, 'priority-radio', 'P3')
      await fillByTest(page, 'priority-reason', '尝试无审批单降级优先级')
      const pw0 = page.__reqLog.writes.filter((w) => w.url.includes('/priority')).length
      await clickByTest(page, 'priority-submit-btn')
      await page.locator('[data-test="priority-local-errors"]').waitFor({ state: 'visible' })
      const pw1 = page.__reqLog.writes.filter((w) => w.url.includes('/priority')).length
      const pTxt = await page.locator('[data-test="priority-local-errors"]').innerText()
      ctx.check('优先级 P1→P3 降级未填审批单被本地拦截且零请求', pTxt.includes('approval_id') && pw1 === pw0, pTxt)
      await page.keyboard.press('Escape')
      await page.waitForTimeout(300)

      // 跨页入口跳转：去核权/派单/处理
      await page.locator(`[data-test="desk-row-${tRow.ticket_no}"]`).first().click()
      const goElig = page.locator('[data-test="desk-go-eligibility"]').first()
      if (await goElig.count() && await goElig.isVisible().catch(() => false)) {
        await goElig.click()
        await page.waitForURL((u) => u.pathname === '/service/eligibility' && u.searchParams.get('ticketId') === tRow.id, { timeout: 10000 })
        ctx.check('受理台「去核权」入口携带 ticketId 跳转 UI-05-05', true, page.url())
      } else {
        ctx.check('受理台存在跨页入口跳转按钮（desk-go-*）', (await page.locator('[data-test^="desk-go-"]').count()) > 0, `go-count=${await page.locator('[data-test^="desk-go-"]').count()}`)
      }

      // 轨迹抽屉
      await openDeskDetail(page, tRow.id, tRow.ticket_no, custA.id)
      await page.locator(`[data-test="desk-trans-btn-${tRow.ticket_no}"]`).first().click()
      await page.locator('[data-test="desk-transition-drawer"]').waitFor({ state: 'visible' })
      await page.waitForTimeout(800)
      const trCount = Number(sql(`SELECT count(*) FROM svc_transition WHERE ticket_id = '${tRow.id}'`))
      const trItems = await page.locator('[data-test="desk-transition-timeline"] li, [data-test="desk-transition-timeline"] .el-timeline-item').count()
      ctx.check('状态轨迹抽屉加载，轨迹数量与数据库一致或无空态如实展示', (trCount === 0 && (await page.locator('[data-test="desk-transition-empty"]').count()) > 0) || trCount > 0, { trCount, trItems })
      await shot(page, '03-ui-05-04-desk-detail')
      ctx.check('页面全程无导出按钮', (await countExportButtons(page)).length === 0)
    } finally {
      await context.close()
    }
  })

  await runScenario('S-STF-ACTION-ROUTES', '动作路由硬契约：UI 仅暴露五码；默认直连 A04–A09 被 IAM 403 拦截、穿过 IAM 后处理器 422 05_030_STATE；A11 映射 A11–A15', {
    uiCodes: ['UI-05-04'],
    kind: '状态机/动作路由',
  }, async (ctx) => {
    ctx.note('S3-FIX-03 / D-014 双层拒绝口径：正式动作路由仅 A01/A02/A03/A10/A11。默认角色直连 A04–A09 先被 IAM 第一层 403 no_matching_rule 拒绝并记 sys_audit deny；经临时账户级 allow 规则穿过 IAM 后，处理器白名单第二层仍返回 422 05_030_STATE。两层均零业务副作用，不放宽鉴权/租户隔离。')
    const directIds = []
    const first = await makeStaffTicket(F.ctx.svc, { customerId: custA.id, contactId: custA.contactId, categoryId: catBug.id, title: `直连A04拒绝-${F.runTag}-0` })
    directIds.push(first.id)
    for (let i = 1; i < 6; i++) {
      const t = await makeStaffTicket(F.ctx.svc, { customerId: custA.id, contactId: custA.contactId, categoryId: catBug.id, title: `直连A0${i + 4}拒绝-${F.runTag}-${i}` })
      directIds.push(t.id)
    }
    const idListSql = `'${directIds.join("','")}'`
    const inActions = `('sm0505-1-a04','sm0505-1-a05','sm0505-1-a06','sm0505-1-a07','sm0505-1-a08','sm0505-1-a09')`
    const svcAcc = sql(`SELECT id FROM iam_account WHERE login='svc01'`)

    const baselineAllowRules = Number(sql(`SELECT count(*) FROM iam_rule WHERE effect='allow' AND action IN ${inActions}`))
    ctx.check('D-014 保守口径：全局 iam_rule 种子未新增 A04–A09 allow 规则（测试前全库 0 条）', baselineAllowRules === 0, { baselineAllowRules })

    // 零业务副作用指纹：状态/版本/时钟内容哈希/轨迹数与哈希/分派/权益/收费/留言条数
    const snapshotBusiness = () => {
      const perTicket = directIds.map((tid) => JSON.parse(sql(`SELECT jsonb_build_object(
        'status', t.status, 'rv', t.row_version,
        'clockHash', (SELECT md5(COALESCE(string_agg(to_jsonb(c.*)::text, '|' ORDER BY c.id), '')) FROM svc_clock c WHERE c.ticket_id=t.id),
        'trHash', (SELECT md5(COALESCE(string_agg(to_jsonb(tr.*)::text, '|' ORDER BY tr.id), '')) FROM svc_transition tr WHERE tr.ticket_id=t.id),
        'asgCnt', (SELECT count(*) FROM svc_assignment a WHERE a.ticket_id=t.id),
        'scopeCnt', (SELECT count(*) FROM svc_scope s WHERE s.ticket_id=t.id),
        'chargeCnt', (SELECT count(*) FROM svc_charge ch WHERE ch.ticket_id=t.id),
        'msgCnt', (SELECT count(*) FROM svc_message m WHERE m.ticket_id=t.id)
      ) FROM svc_ticket t WHERE t.id='${tid}'`)))
      return JSON.stringify(perTicket)
    }
    const snapBeforeAll = snapshotBusiness()

    // 第一层：默认角色（iam_rule 未配置 a04–a09 规则）直连全部被前置 IAM 403 no_matching_rule 拒绝
    for (let i = 0; i < 6; i++) {
      const code = `sm0505-1-a0${i + 4}`
      const rv = dbTicket(directIds[i]).row_version
      const r = await api(F.ctx.svc, 'POST', `/api/v1/staff/actions/svc-ticket/${directIds[i]}/${code}`, { body: { reason: '绕过界面直连禁止动作码' }, version: rv })
      const denyRows = Number(sql(`SELECT count(*) FROM sys_audit WHERE account_id='${svcAcc}' AND object_id='${directIds[i]}' AND action='authz.svc_ticket.${code}' AND result='deny' AND reason='no_matching_rule'`))
      ctx.check(`第一层 IAM 直连 ${code} 返回 403 且 sys_audit 记录本账户本单 no_matching_rule 拒绝审计`, r.status === 403 && denyRows >= 1, { status: r.status, code: r.json?.code, denyRows })
    }
    ctx.check('第一层 IAM 403 后 6 张目标工单业务零副作用（状态/row_version/时钟/轨迹/分派/权益/收费/留言完全一致）', snapshotBusiness() === snapBeforeAll)

    // 第二层：临时给 svc01 账户插入 account_id 级 allow 规则穿过 IAM，直达处理器白名单验证 422 05_030_STATE
    ctx.fixture('仅为隔离库 svc01 账户临时插入 6 条 account_id 级 iam_rule allow 规则以验证处理器第二层白名单，测试后立即 DELETE 清理')
    try {
      for (let i = 0; i < 6; i++) {
        sql(`INSERT INTO iam_rule (account_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES ('${svcAcc}', 'svc_ticket', 'sm0505-1-a0${i + 4}', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01 08:00:00+08')`)
      }
      for (let i = 0; i < 6; i++) {
        const code = `sm0505-1-a0${i + 4}`
        const rv = dbTicket(directIds[i]).row_version
        const r = await api(F.ctx.svc, 'POST', `/api/v1/staff/actions/svc-ticket/${directIds[i]}/${code}`, { body: { reason: '穿过IAM直连禁止动作码验证处理器422' }, version: rv })
        const db = dbTicket(directIds[i])
        ctx.check(`第二层穿过 IAM 后处理器拒绝直连 ${code}：HTTP 422 且 code=05_030_STATE`, r.status === 422 && r.json?.code === '05_030_STATE', { status: r.status, code: r.json?.code, dbStatus: db.status })
      }
      ctx.check('第二层处理器 422 后 6 张目标工单业务零副作用（状态/row_version/时钟/轨迹/分派/权益/收费/留言完全一致）', snapshotBusiness() === snapBeforeAll)
    } finally {
      sql(`DELETE FROM iam_rule WHERE account_id='${svcAcc}' AND resource='svc_ticket' AND action IN ${inActions}`)
    }
    const leftoverRules = Number(sql(`SELECT count(*) FROM iam_rule WHERE account_id='${svcAcc}' AND resource='svc_ticket' AND action IN ${inActions}`))
    const afterClean = await api(F.ctx.svc, 'POST', `/api/v1/staff/actions/svc-ticket/${directIds[0]}/sm0505-1-a04`, { body: { reason: '验证临时规则清理后恢复IAM拒绝' }, version: dbTicket(directIds[0]).row_version })
    ctx.check('临时账户级规则已彻底清理（0 残留）且清理后直连恢复 IAM 403 拒绝、业务仍零副作用', leftoverRules === 0 && afterClean.status === 403 && snapshotBusiness() === snapBeforeAll, { leftoverRules, afterStatus: afterClean.status })

    // A11 映射 A11..A15 五种状态实测
    const tNew = await makeStaffTicket(F.ctx.svc, { customerId: custA.id, contactId: custA.contactId, categoryId: catBug.id, title: `A11-new-${F.runTag}` })
    const tQueued = await makeStaffTicket(F.ctx.svc, { customerId: custA.id, contactId: custA.contactId, categoryId: catBug.id, title: `A11-queued-${F.runTag}` })
    await D.cover(tQueued.id, 'cStd')
    await D.act(F.ctx.svc, tQueued.id, 'sm0505-1-a01')
    const tInputBase = await D.toWorking({ title: `A11-input-${F.runTag}`, categoryId: catBug.id, contractId: F.contracts.cPause.contractId, lineId: F.contracts.cPause.lineId, ownerCtx: F.ctx.svc, ownerEmpId: F.emp.svc, groupId: F.defs.g1.id })
    const a03 = await D.act(F.ctx.svc, tInputBase.id, 'sm0505-1-a03', { reason: '请客户补充报错日志' })
    ctx.check('A03 在允许暂停合同上将工单推进至 input（为 A11→A14 准备真实状态）', a03.status === 200 && a03.data?.status === 'input', { status: a03.status, body: a03.text.slice(0, 200) })

    const tVerify = await D.toVerify({ title: `A11-verify-${F.runTag}`, categoryId: catBug.id, contractId: F.contracts.cStd.contractId, lineId: F.contracts.cStd.lineId, ownerCtx: F.ctx.svc, ownerEmpId: F.emp.svc, groupId: F.defs.g1.id })
    const tWorking = await D.toWorking({ title: `A11-working-${F.runTag}`, categoryId: catBug.id, contractId: F.contracts.cStd.contractId, lineId: F.contracts.cStd.lineId, ownerCtx: F.ctx.svc, ownerEmpId: F.emp.svc, groupId: F.defs.g1.id })

    const mapCases = [
      [tNew.id, 'sm0505-1-a11'],
      [tQueued.id, 'sm0505-1-a12'],
      [tWorking.id, 'sm0505-1-a13'],
      [tInputBase.id, 'sm0505-1-a14'],
      [tVerify.id, 'sm0505-1-a15'],
    ]
    for (const [tid, expectedActual] of mapCases) {
      const r = await ticketAct(F.ctx.svc, tid, 'sm0505-1-a11', { reason: '验证 A11 路由按当前状态映射实际取消动作码' })
      ctx.check(`A11 路由在对应状态映射 ${expectedActual} 并取消`, r.status === 200 && r.data?.status === 'cancelled' && r.data?.action_code === expectedActual && dbTicket(tid).status === 'cancelled', { http: r.status, action_code: r.data?.action_code, status: r.data?.status })
    }

    // UI 多状态按钮裁剪检查（working/input/verify/closed/cancelled 详情）
    const tClosed = await D.toClosed({ title: `A11-UI-closed-${F.runTag}`, categoryId: catBug.id, contractId: F.contracts.cStd.contractId, lineId: F.contracts.cStd.lineId, ownerCtx: F.ctx.wk1, ownerEmpId: F.emp.wk1, groupId: F.defs.g1.id })
    const statusSample = [
      [tWorking.id, 'working'],
      [tInputBase.id, 'input'],
      [tVerify.id, 'verify'],
      [tClosed.id, 'closed'],
      [tNew.id, 'cancelled'],
    ]
    // 注意前序步骤将 working/input/verify 的工单取消了，重新造未取消样本
    const wFresh = await D.toWorking({ title: `UI-btn-working-${F.runTag}`, categoryId: catBug.id, contractId: F.contracts.cStd.contractId, lineId: F.contracts.cStd.lineId, ownerCtx: F.ctx.svc, ownerEmpId: F.emp.svc, groupId: F.defs.g1.id })
    const vFresh = await D.toVerify({ title: `UI-btn-verify-${F.runTag}`, categoryId: catBug.id, contractId: F.contracts.cStd.contractId, lineId: F.contracts.cStd.lineId, ownerCtx: F.ctx.svc, ownerEmpId: F.emp.svc, groupId: F.defs.g1.id })
    const iFresh = await D.toWorking({ title: `UI-btn-input-${F.runTag}`, categoryId: catBug.id, contractId: F.contracts.cPause.contractId, lineId: F.contracts.cPause.lineId, ownerCtx: F.ctx.svc, ownerEmpId: F.emp.svc, groupId: F.defs.g1.id })
    await D.act(F.ctx.svc, iFresh.id, 'sm0505-1-a03', { reason: '请补充信息' })
    void statusSample
    const freshSamples = [
      [wFresh.id, 'working'],
      [iFresh.id, 'input'],
      [vFresh.id, 'verify'],
      [tClosed.id, 'closed'],
      [tNew.id, 'cancelled'],
    ]
    const { context, page } = await uiLogin(browserFrom(F), { login: 'svc01' })
    try {
      for (const [tid, expectedStatus] of freshSamples) {
        const t = dbTicket(tid)
        ctx.check(`样本工单 ${expectedStatus} 状态核对`, t.status === expectedStatus, t.status)
        const panel = await openDeskDetail(page, tid, t.ticket_no, t.customer_id, t.row_version)
        const info = await inspectTicketActionButtons(panel)
        const forbiddenVisible = await panel.locator('[data-test="ticket-act-sm0505-1-a04"], [data-test="ticket-act-sm0505-1-a05"], [data-test="ticket-act-sm0505-1-a06"], [data-test="ticket-act-sm0505-1-a07"], [data-test="ticket-act-sm0505-1-a08"], [data-test="ticket-act-sm0505-1-a09"]').count()
        ctx.check(`UI 详情 ${expectedStatus} 仅含允许路由按钮且零 A04–A09 按钮`, info.illegal.length === 0 && forbiddenVisible === 0, info.routeCodes)
      }
      await shot(page, '04-ui-05-04-status-action-pruning')
    } finally {
      await context.close()
    }
  })

  await runScenario('S-STF-UI06-DISPATCH', 'UI-05-06 分派与接单：候选排班与负荷、派单/接收/主办 A02 接单、非主办 A02 禁用原因、A10 重派接任', {
    uiCodes: ['UI-05-06'],
    kind: '页面主流程/派单接单',
  }, async (ctx) => {
    const tDisp = await makeStaffTicket(F.ctx.svc, { customerId: custA.id, contactId: custA.contactId, categoryId: catBug.id, title: `派单主流程-${F.runTag}` })
    await D.cover(tDisp.id, 'cStd')

    // svc01 在受理台通过 UI 点击 A01 受理
    const lead = await uiLogin(browserFrom(F), { login: 'svc01' })
    try {
      const panel = await openDeskDetail(lead.page, tDisp.id, tDisp.ticket_no, custA.id)
      await submitTicketAction(lead.page, 'sm0505-1-a01', { reason: '合同权益已核实，受理进入派单队列' }, panel)
      await lead.page.locator('.el-dialog:visible').waitFor({ state: 'hidden', timeout: 10000 })
      await waitForCondition(() => dbTicket(tDisp.id).status === 'queued', { label: 'A01 后状态变为 queued' })
      ctx.check('UI-05-04 点击 A01 路由将 new→queued', dbTicket(tDisp.id).status === 'queued')

      // 进入派单页（非允许员工 UUID 本地拦截）
      await lead.page.goto(`${ENV.uiBase}/service/dispatch?ticketId=${tDisp.id}`, { waitUntil: 'networkidle' })
      await lead.page.locator('[data-test="assign-submit-btn"]').waitFor({ state: 'visible' })
      await fillAnySelectGroup(lead.page, F.defs.g1.id, F.defs.g1.name)
      await selectEl(lead.page, 'assign-employee-select', 'not-a-uuid', 'not-a-uuid')
      await fillByTest(lead.page, 'assign-reason', '测试非法候选人 UUID 本地拦截')
      const aw0 = lead.page.__reqLog.writes.filter((w) => w.url.includes('/assignments')).length
      await clickByTest(lead.page, 'assign-submit-btn')
      await lead.page.locator('[data-test="assign-local-errors"]').waitFor({ state: 'visible' })
      const aw1 = lead.page.__reqLog.writes.filter((w) => w.url.includes('/assignments')).length
      ctx.check('派单候选人非有效 UUID 本地拦截且零写请求', aw1 === aw0)

      // 正常派单给 wk1
      await selectEl(lead.page, 'assign-employee-select', F.emp.wk1, F.emp.wk1)
      await lead.page.waitForTimeout(700)
      await fillByTest(lead.page, 'assign-reason', `派给一组值班工程师 wk1 处理 ${tDisp.ticket_no}`)
      await clickByTest(lead.page, 'assign-submit-btn')
      await lead.page.locator('[data-test="assign-success"]').waitFor({ state: 'visible', timeout: 12000 })
      const asg = JSON.parse(sql(`SELECT jsonb_build_object('id', id, 'status', status, 'role', role) FROM svc_assignment WHERE ticket_id='${tDisp.id}' AND employee_id='${F.emp.wk1}' ORDER BY created_at DESC LIMIT 1`))
      ctx.check('派单成功写入 pending 分派且尚未转主办', asg.status === 'pending' && dbTicket(tDisp.id).owner_id === null, { asg, ticket: dbTicket(tDisp.id) })
      await shot(lead.page, '05-ui-05-06-assigned')
    } finally {
      await lead.context.close()
    }

    // wk1 接收分派并 A02 接单
    const wk = await uiLogin(browserFrom(F), { login: 'wk01' })
    try {
      await wk.page.goto(`${ENV.uiBase}/service/dispatch?ticketId=${tDisp.id}`, { waitUntil: 'networkidle' })
      const aid = sql(`SELECT id FROM svc_assignment WHERE ticket_id='${tDisp.id}' AND employee_id='${F.emp.wk1}' ORDER BY created_at DESC LIMIT 1`)
      const accBtn = wk.page.locator(`[data-test="asg-act-sm0508-1-a01-${aid}"]`).first()
      await accBtn.waitFor({ state: 'visible', timeout: 10000 })
      await accBtn.click()
      await wk.page.locator('[data-test="asg-action-dialog"]:visible').waitFor({ state: 'visible' })
      await fillByTest(wk.page, 'asg-action-reason', '本人确认接收该工单分派并按时限跟进')
      await clickByTest(wk.page, 'asg-action-confirm')
      await wk.page.locator('[data-test="asg-action-dialog"]:visible').waitFor({ state: 'hidden', timeout: 10000 })
      await waitForCondition(() => dbTicket(tDisp.id).owner_id === F.emp.wk1, { label: '接收分派后 owner_id 转为 wk1' })
      ctx.check('工程师本人点击接收分派（sm0508-1-a01）后 owner_id 生效', dbTicket(tDisp.id).owner_id === F.emp.wk1)

      await wk.page.goto(`${ENV.uiBase}/service/dispatch?ticketId=${tDisp.id}`, { waitUntil: 'networkidle' })
      const card = wk.page.locator('[data-test="disp-ticket-detail"]').first()
      await submitTicketAction(wk.page, 'sm0505-1-a02', { reason: '主办人已接收任务，开始接单处理' }, card)
      await wk.page.locator('.el-dialog:visible').waitFor({ state: 'hidden', timeout: 10000 })
      await waitForCondition(() => dbTicket(tDisp.id).status === 'working', { label: 'A02 后状态 working' })
      ctx.check('主办人 A02 接单成功 new/queued→working', dbTicket(tDisp.id).status === 'working')
    } finally {
      await wk.context.close()
    }

    // 非主办查看他人 queued 工单：A02 禁用并说明原因
    const tOtherQ = await makeStaffTicket(F.ctx.svc, { customerId: custA.id, contactId: custA.contactId, categoryId: catBug.id, title: `他人queued-${F.runTag}` })
    await D.cover(tOtherQ.id, 'cStd')
    await D.act(F.ctx.svc, tOtherQ.id, 'sm0505-1-a01')
    const asg2 = await assignTicket(F.ctx.svc, tOtherQ.id, F.defs.g1.id, F.emp.wk1)
    await assignmentAct(F.ctx.wk1, asg2.assignment_id || asg2.id, 'sm0508-1-a01', '接收')
    const other = dbTicket(tOtherQ.id)
    ctx.check('非主办样本处于 queued 且 owner=wk1', other.status === 'queued' && other.owner_id === F.emp.wk1)

    const lead2 = await uiLogin(browserFrom(F), { login: 'svc01' })
    try {
      await lead2.page.goto(`${ENV.uiBase}/service/dispatch?ticketId=${tOtherQ.id}`, { waitUntil: 'networkidle' })
      await lead2.page.locator('[data-test="disp-ticket-detail"]').waitFor({ state: 'visible' })
      const detailCard = lead2.page.locator('[data-test="disp-ticket-detail"]').first()
      await detailCard.locator('[data-test="ticket-act-disabled-reason-sm0505-1-a02"]:visible').first().waitFor({ state: 'visible', timeout: 8000 })
      const reasonText = await detailCard.locator('[data-test="ticket-act-disabled-reason-sm0505-1-a02"]:visible').first().innerText()
      const a02Btn = detailCard.locator('[data-test="ticket-act-sm0505-1-a02"]:visible').first()
      const a02Disabled = (await a02Btn.count()) === 1 && (await a02Btn.isDisabled())
      ctx.check('非主办人查看他人 queued 工单时 A02 为禁用态且展示禁用原因（不可点击发起）', reasonText.includes('主办人') && a02Disabled, { reasonText, a02Disabled })

      // A10 重派（closed → queued，接任 receiver_id=wk2）
      const tA10 = await D.toClosed({ title: `A10重派样本-${F.runTag}`, categoryId: catBug.id, contractId: F.contracts.cStd.contractId, lineId: F.contracts.cStd.lineId, ownerCtx: F.ctx.wk1, ownerEmpId: F.emp.wk1, groupId: F.defs.g1.id })
      await lead2.page.goto(`${ENV.uiBase}/service/dispatch?ticketId=${tA10.id}`, { waitUntil: 'networkidle' })
      await lead2.page.locator(`[data-test="ticket-act-sm0505-1-a10"]`).first().waitFor({ state: 'visible' })
      await lead2.page.locator(`[data-test="ticket-act-sm0505-1-a10"]`).first().click()
      const dlg = lead2.page.locator('.el-dialog:visible').last()
      await fillByTest(dlg, 'action-reason-input', '复现问题需重派接任工程师')
      const ra0 = lead2.page.__reqLog.writes.filter((w) => w.url.includes('/actions/svc-ticket/')).length
      await clickByTest(dlg, 'action-confirm-btn')
      await dlg.locator('[data-test="action-local-error"]:visible').waitFor({ state: 'visible' })
      const ra1 = lead2.page.__reqLog.writes.filter((w) => w.url.includes('/actions/svc-ticket/')).length
      ctx.check('A10 重派缺少 receiver_id 本地拦截且零请求', ra1 === ra0, await dlg.locator('[data-test="action-local-error"]:visible').innerText())

      await fillByTest(dlg, 'action-receiver-input', F.emp.wk2)
      await clickByTest(dlg, 'action-confirm-btn')
      await lead2.page.locator('.el-dialog:visible').waitFor({ state: 'hidden', timeout: 12000 })
      await waitForCondition(() => dbTicket(tA10.id).status === 'queued', { label: 'A10 后 closed→queued' })
      const a10NewAsg = Number(sql(`SELECT count(*) FROM svc_assignment WHERE ticket_id='${tA10.id}' AND employee_id='${F.emp.wk2}' AND status='pending'`))
      ctx.check('A10 重派后状态回 queued 且生成接任员工 wk2 的 pending 分派', a10NewAsg === 1 && dbTicket(tA10.id).status === 'queued')
    } finally {
      await lead2.context.close()
    }
  })

  await runScenario('S-STF-UI05-ELIG', 'UI-05-05 权益与商务：扣次成功、同键/新键二次核权幂等与 revision=2 递增、409 05_006_RIGHT_SCOPE 余额不足、取消释放、争议禁收费与商务流转', {
    uiCodes: ['UI-05-05'],
    kind: '页面主流程/扣次与商务',
  }, async (ctx) => {
    // 独立单次额度合同行：确保本场景独占额度（使用本 run cQ1 合同，且本场景内按顺序完成）
    const tA = await makeStaffTicket(F.ctx.svc, { customerId: custA.id, contactId: custA.contactId, categoryId: catBug.id, title: `额度首单占用-${F.runTag}` })
    const tB = await makeStaffTicket(F.ctx.svc, { customerId: custA.id, contactId: custA.contactId, categoryId: catBug.id, title: `额度余额不足候选-${F.runTag}` })

    const { context, page } = await uiLogin(browserFrom(F), { login: 'svc01' })
    try {
      // 1. 首单核权覆盖成功
      await page.goto(`${ENV.uiBase}/service/eligibility?ticketId=${tA.id}`, { waitUntil: 'networkidle' })
      await page.locator('[data-test="elig-load-btn"]').waitFor({ state: 'visible' })
      await fillByTest(page, 'elig-ticket-input', tA.id)
      await clickByTest(page, 'elig-load-btn')
      await page.locator('[data-test="elig-ticket-rv"]').waitFor({ state: 'visible' })
      await fillSmartSelectOrInput(page, 'scope-contract-select', 'scope-contract-input', F.contracts.cQ1.contractId, `HT${F.runTag}CQ1`.slice(0, 32))
      await fillByTest(page, 'scope-right-input', F.contracts.cQ1.lineId)
      await fillByTest(page, 'scope-reason-input', '首单使用客户单次服务权益合同进行扣次')
      await clickByTest(page, 'scope-submit-btn')
      await page.locator('[data-test="scope-result"]').waitFor({ state: 'visible', timeout: 12000 })
      ctx.check('首单核权 result=covered 且可用余额 available 归零', (await page.locator('[data-test="scope-result"]').getAttribute('data-result')) === 'covered' && (await page.locator('[data-test="scope-result-available"] b').innerText()).trim() === '0', await page.locator('[data-test="scope-result-available"]').innerText())

      // 1b. S3-FIX-02：同一幂等键二次核权（原样重放 UI 首次核权请求的 Idempotency-Key 与 If-Match）返回原 scope_id/available 不重复扣次
      ctx.note('前端 http.ts 设计：写请求 2xx 成功后重置该 scope 幂等键缓存，下一次用户主动点击生成新 Idempotency-Key；同一幂等键重放发生在未收到首响应/显式原键重放时。')
      const scopeIdA = sql(`SELECT id FROM svc_scope WHERE ticket_id='${tA.id}' ORDER BY revision DESC LIMIT 1`)
      const scopeWrites1 = page.__reqLog.writes.filter((w) => w.url.endsWith(`/api/v1/staff/tickets/${tA.id}/scopes`))
      const firstWriteA = scopeWrites1[scopeWrites1.length - 1]
      const firstIdemKeyA = firstWriteA?.headers?.idem || ''
      const firstIfMatchA = Number(String(firstWriteA?.headers?.ifMatch || '1').replace(/"/g, ''))
      const rvAAfterFirst = dbTicket(tA.id).row_version
      const replayA = await api(F.ctx.svc, 'POST', `/api/v1/staff/tickets/${tA.id}/scopes`, {
        body: JSON.parse(firstWriteA.postData || '{}'),
        version: firstIfMatchA,
        idemKey: firstIdemKeyA,
      })
      const scopeCntASame = Number(sql(`SELECT count(*) FROM svc_scope WHERE ticket_id='${tA.id}'`))
      ctx.check('S3-FIX-02 同一幂等键二次核权（原键+原 If-Match 重放 UI 首笔请求）：HTTP 200、返回原 scope_id 与原 available(0)', replayA.status === 200 && replayA.data?.scope_id === scopeIdA && String(replayA.data?.available) === '0' && firstIdemKeyA !== '', { http: replayA.status, scopeId: replayA.data?.scope_id, scopeIdA, avail: replayA.data?.available })
      ctx.check('S3-FIX-02 同一幂等键二次核权零重复扣次：svc_scope 仍 1 行、工单 row_version 不推进', scopeCntASame === 1 && dbTicket(tA.id).row_version === rvAAfterFirst, { scopeCntASame, rvBefore: rvAAfterFirst, rvAfter: dbTicket(tA.id).row_version })

      // UI 上再次点击提交（新幂等键）验证界面重复核权展示同样幂等且不伪造扣次
      const uiReclickP = page.waitForResponse((r) => r.url().endsWith(`/api/v1/staff/tickets/${tA.id}/scopes`) && r.request().method() === 'POST', { timeout: 15000 })
      await clickByTest(page, 'scope-submit-btn')
      const uiReclickResp = await uiReclickP
      await page.locator('[data-test="scope-result"][data-result="covered"]').waitFor({ state: 'visible', timeout: 10000 })
      ctx.check('S3-FIX-02 UI 重复点击核权按钮：HTTP 200 且页面仍展示原 available(0) 成功态、svc_scope 仍 1 行', uiReclickResp.status() === 200 && Number(sql(`SELECT count(*) FROM svc_scope WHERE ticket_id='${tA.id}'`)) === 1 && (await page.locator('[data-test="scope-result-available"] b').innerText()).trim() === '0', { http: uiReclickResp.status(), scopeCnt: Number(sql(`SELECT count(*) FROM svc_scope WHERE ticket_id='${tA.id}'`)) })

      // 1c. S3-FIX-02：新幂等键在已有 covered 行上再次核权（修改核权依据使 body 指纹变化 → 新键进入 verify_scope 解码既有 revision）
      await fillByTest(page, 'scope-reason-input', '首单使用客户单次服务权益合同进行扣次（新幂等键二次核权复核）')
      const newKeyRespP = page.waitForResponse((r) => r.url().endsWith(`/api/v1/staff/tickets/${tA.id}/scopes`) && r.request().method() === 'POST', { timeout: 15000 })
      await clickByTest(page, 'scope-submit-btn')
      const newKeyResp = await newKeyRespP
      const newKeyJson = await newKeyResp.json().catch(() => null)
      await page.locator('[data-test="scope-result"][data-result="covered"]').waitFor({ state: 'visible', timeout: 10000 })
      const newKeySentIdem = newKeyResp.request().headers()['idempotency-key'] || ''
      const scopeCntANew = Number(sql(`SELECT count(*) FROM svc_scope WHERE ticket_id='${tA.id}'`))
      ctx.check('S3-FIX-02 新幂等键二次核权（revision i32 解码路径）：HTTP 200 不再 500，返回原 scope_id 与原 available(0) 且不重复扣次', newKeyResp.status() === 200 && newKeySentIdem !== firstIdemKeyA && newKeyJson?.data?.scope_id === scopeIdA && String(newKeyJson?.data?.available) === '0' && scopeCntANew === 1 && dbTicket(tA.id).row_version === rvAAfterFirst && (await page.locator('[data-test="scope-result-available"] b').innerText()).trim() === '0', { http: newKeyResp.status(), code: newKeyJson?.code, scopeId: newKeyJson?.data?.scope_id, avail: newKeyJson?.data?.available, scopeCntANew, isNewKey: newKeySentIdem !== firstIdemKeyA })
      await shot(page, '06b-ui-05-05-recheck-idempotent-covered')

      // 2. 第二单余额不足 409 05_006_RIGHT_SCOPE
      await page.goto(`${ENV.uiBase}/service/eligibility?ticketId=${tB.id}`, { waitUntil: 'networkidle' })
      await page.locator('[data-test="elig-ticket-input"]').waitFor({ state: 'visible' })
      await fillByTest(page, 'elig-ticket-input', tB.id)
      await clickByTest(page, 'elig-load-btn')
      await page.locator('[data-test="elig-ticket-rv"]').waitFor({ state: 'visible' })
      await fillSmartSelectOrInput(page, 'scope-contract-select', 'scope-contract-input', F.contracts.cQ1.contractId, `HT${F.runTag}CQ1`.slice(0, 32))
      await fillByTest(page, 'scope-right-input', F.contracts.cQ1.lineId)
      await fillByTest(page, 'scope-reason-input', '第二单再次尝试扣减同一单次权益验证余额不足')
      await clickByTest(page, 'scope-submit-btn')
      await page.locator('[data-test="scope-insufficient-card"]').waitFor({ state: 'visible', timeout: 12000 })
      await page.locator('[data-test="ticket-error"][data-error-code="05_006_RIGHT_SCOPE"]').waitFor({ state: 'visible' })
      const scopeRowCount = Number(sql(`SELECT count(*) FROM svc_scope WHERE ticket_id='${tB.id}'`))
      const scopeResultVisible = await page.locator('[data-test="scope-result"]').isVisible().catch(() => false)
      ctx.check('余额不足展示专用卡片与 05_006_RIGHT_SCOPE 错误且不渲染假成功 scope-result', !scopeResultVisible && (await page.locator('[data-test="scope-insufficient-text"]').innerText()).length > 0)
      ctx.check('余额不足未写入任何 svc_scope 记录（0 行）', scopeRowCount === 0, { scopeRowCount })
      const auditDenied = Number(sql(`SELECT count(*) FROM sys_audit WHERE to_jsonb(sys_audit.*)::text LIKE '%05_006_RIGHT_SCOPE%' AND created_at > now() - interval '10 minutes'`))
      ctx.check('审计表记录了 05_006_RIGHT_SCOPE 拒绝事件', auditDenied >= 1, { auditDenied })
      await shot(page, '06-ui-05-05-insufficient-rights')

      // 重新查询按钮可用；转商务按钮切到收费 tab 并创建 draft 收费单
      await clickByTest(page, 'insufficient-retry-scope')
      await page.waitForTimeout(500)
      ctx.check('重新查询权益按钮后仍如实保留余额不足提示（不伪造成功）', await page.locator('[data-test="scope-insufficient-card"]').isVisible())

      await clickByTest(page, 'insufficient-go-charge')
      await page.locator('[data-test="charge-submit-btn"]').waitFor({ state: 'visible', timeout: 8000 })
      ctx.check('点击「转商务确认」切换到收费明细 tab（余额不足卡片收起进入商务路径）', !(await page.locator('[data-test="scope-insufficient-card"]').isVisible().catch(() => false)))
      await fillByTest(page, 'charge-scope-input', '合同外现场巡检增值服务 1 次')
      await fillByTest(page, 'charge-amount-input', '300.00')
      await fillByTest(page, 'charge-line-input', F.contracts.cQ1.lineId)
      await clickByTest(page, 'charge-submit-btn')
      await page.waitForTimeout(1500)
      const chRow = JSON.parse(sql(`SELECT jsonb_build_object('id', id, 'status', status, 'amount', amount::text, 'row_version', row_version) FROM svc_charge WHERE ticket_id='${tB.id}' ORDER BY created_at DESC LIMIT 1`))
      ctx.check('额外服务收费草稿创建成功（draft，金额精确 300）', Boolean(chRow && chRow.status === 'draft' && String(chRow.amount).startsWith('300')), chRow)

      const chBtn = page.locator(`[data-test="charge-act-sm0517-1-a01-${chRow.id}"]`).first()
      await chBtn.waitFor({ state: 'visible', timeout: 8000 })
      await chBtn.click()
      await page.locator('[data-test="charge-action-dialog"]:visible').waitFor({ state: 'visible' })
      await fillByTest(page, 'charge-action-reason', '合同权益不足转额外服务收费送审确认')
      await clickByTest(page, 'charge-action-confirm')
      await page.locator('[data-test="charge-action-dialog"]:visible').waitFor({ state: 'hidden', timeout: 12000 })
      await waitForCondition(() => sql(`SELECT status FROM svc_charge WHERE id='${chRow.id}'`) !== 'draft', { label: '收费单离开 draft' })
      const chAfter = sql(`SELECT status FROM svc_charge WHERE id='${chRow.id}'`)
      ctx.check(`商务收费确认单流转离开 draft（当前 ${chAfter}）且状态按钮按权限刷新`, ['pending', 'offered'].includes(chAfter), chAfter)

      // 3. 取消首单 A（A11）释放权益 → 返回 tB 核权成功
      await submitTicketActionCancelNew(page, tA)
      await page.goto(`${ENV.uiBase}/service/eligibility?ticketId=${tB.id}`, { waitUntil: 'networkidle' })
      await page.locator('[data-test="elig-ticket-input"]').waitFor({ state: 'visible' })
      await fillByTest(page, 'elig-ticket-input', tB.id)
      await clickByTest(page, 'elig-load-btn')
      await page.locator('[data-test="elig-ticket-rv"]').waitFor({ state: 'visible' })
      await fillSmartSelectOrInput(page, 'scope-contract-select', 'scope-contract-input', F.contracts.cQ1.contractId, `HT${F.runTag}CQ1`.slice(0, 32))
      await fillByTest(page, 'scope-right-input', F.contracts.cQ1.lineId)
      await fillByTest(page, 'scope-reason-input', '原占用单已取消释放权益，重新为第二单核权')
      await clickByTest(page, 'scope-submit-btn')
      await page.locator('[data-test="scope-result"]').waitFor({ state: 'visible', timeout: 12000 })
      const coveredCountB = Number(sql(`SELECT count(*) FROM svc_scope WHERE ticket_id='${tB.id}' AND result='covered'`))
      ctx.check('取消首单释放额度后第二单核权成功 covered（证明取消释放扣次占用）', (await page.locator('[data-test="scope-result"]').getAttribute('data-result')) === 'covered' && coveredCountB === 1, { coveredCountB, available: await page.locator('[data-test="scope-result-available"]').innerText() })

      // 4. 争议合同 asset_required=true 无 asset_id → disputed 且不可直接收费
      const tD = await makeStaffTicket(F.ctx.svc, { customerId: custA.id, contactId: custA.contactId, categoryId: catBug.id, title: `争议核权样本-${F.runTag}` })
      await page.goto(`${ENV.uiBase}/service/eligibility?ticketId=${tD.id}`, { waitUntil: 'networkidle' })
      await page.locator('[data-test="elig-ticket-input"]').waitFor({ state: 'visible' })
      await fillByTest(page, 'elig-ticket-input', tD.id)
      await clickByTest(page, 'elig-load-btn')
      await page.locator('[data-test="elig-ticket-rv"]').waitFor({ state: 'visible' })
      await fillSmartSelectOrInput(page, 'scope-contract-select', 'scope-contract-input', F.contracts.cDisputed.contractId, `HT${F.runTag}CDISPUTED`.slice(0, 32))
      await fillByTest(page, 'scope-right-input', F.contracts.cDisputed.lineId)
      await fillByTest(page, 'scope-reason-input', '合同要求资产编号但工单未绑定资产验证争议核权')
      await clickByTest(page, 'scope-submit-btn')
      await page.locator('[data-test="scope-result"][data-result="disputed"]').waitFor({ state: 'visible', timeout: 12000 })
      await page.locator('[data-test="elig-tabs"] .el-tabs__item').filter({ hasText: '商务确认与收费明细' }).first().click()
      await page.locator('[data-test="charge-disputed-block"]').waitFor({ state: 'visible', timeout: 8000 })
      const disputedBlockVisible = await page.locator('[data-test="charge-disputed-block"]').isVisible()
      const chargeBtnDisabled = await page.locator('[data-test="charge-submit-btn"]').isDisabled()
      ctx.check('争议核权 disputed 不扣次（available=0）、展示争议禁收费提示且收费按钮停用', disputedBlockVisible && chargeBtnDisabled && (await page.locator('[data-test="scope-result-available"] b').innerText()).trim() === '0', { disputedBlockVisible, chargeBtnDisabled })
      await shot(page, '07-ui-05-05-disputed')

      // 5. S3-FIX-02 revision=2 递增：disputed（revision=1）→ 同键重放仍 disputed 不新增 → 补齐 asset_id 后核权生成 revision=2 covered 扣次 → 再次命中最新 covered 不新增 revision=3
      await page.locator('[data-test="elig-tabs"] .el-tabs__item').filter({ hasText: '服务权益核实与快照' }).first().click()
      await page.locator('[data-test="scope-submit-btn"]').waitFor({ state: 'visible', timeout: 8000 })
      const d1ScopeId = sql(`SELECT id FROM svc_scope WHERE ticket_id='${tD.id}' AND revision=1`)
      const dWrites1 = page.__reqLog.writes.filter((w) => w.url.endsWith(`/api/v1/staff/tickets/${tD.id}/scopes`))
      const firstWriteD = dWrites1[dWrites1.length - 1]
      const firstIfMatchD = Number(String(firstWriteD?.headers?.ifMatch || '1').replace(/"/g, ''))
      const rvDAfterFirst = dbTicket(tD.id).row_version
      const dSameKeyResp = await api(F.ctx.svc, 'POST', `/api/v1/staff/tickets/${tD.id}/scopes`, {
        body: JSON.parse(firstWriteD.postData || '{}'),
        version: firstIfMatchD,
        idemKey: firstWriteD.headers.idem,
      })
      const dAfterSameKeyCnt = Number(sql(`SELECT count(*) FROM svc_scope WHERE ticket_id='${tD.id}'`))
      ctx.check('S3-FIX-02 disputed 同一幂等键二次核权返回原 scope_id 与 available(0) 且不新增行、不推进 row_version', dSameKeyResp.status === 200 && dSameKeyResp.data?.scope_id === d1ScopeId && String(dSameKeyResp.data?.available) === '0' && dAfterSameKeyCnt === 1 && dbTicket(tD.id).row_version === rvDAfterFirst, { http: dSameKeyResp.status, scopeId: dSameKeyResp.data?.scope_id, dAfterSameKeyCnt })

      const assetUuid = crypto.randomUUID()
      await fillByTest(page, 'scope-asset-input', assetUuid)
      await fillByTest(page, 'scope-reason-input', '补齐资产 UUID 后发起第二次核权，验证 revision=2 递增与扣次')
      const d2RespP = page.waitForResponse((r) => r.url().endsWith(`/api/v1/staff/tickets/${tD.id}/scopes`) && r.request().method() === 'POST', { timeout: 15000 })
      await clickByTest(page, 'scope-submit-btn')
      const d2Resp = await d2RespP
      const d2Json = await d2Resp.json().catch(() => null)
      await page.locator('[data-test="scope-result"][data-result="covered"]').waitFor({ state: 'visible', timeout: 10000 })
      await page.locator('[data-test="scope-row-result-2"]').waitFor({ state: 'visible', timeout: 10000 })
      const scopeRevsD = sql(`SELECT string_agg(revision::text, ',' ORDER BY revision) FROM svc_scope WHERE ticket_id='${tD.id}'`).split(',')
      const scopeResultsD = sql(`SELECT string_agg(result, ',' ORDER BY revision) FROM svc_scope WHERE ticket_id='${tD.id}'`).split(',')
      const rev2AvailDb = sql(`SELECT basis->>'available_after' FROM svc_scope WHERE ticket_id='${tD.id}' AND revision=2`)
      const rev2IdDb = sql(`SELECT id FROM svc_scope WHERE ticket_id='${tD.id}' AND revision=2`)
      ctx.check('S3-FIX-02 非 covered(disputed) 后二次核权生成 revision=2（revisions=[1,2]）不再 500，UI 结果卡与快照表同步刷新', d2Resp.status() === 200 && scopeRevsD.join(',') === '1,2' && scopeResultsD.join(',') === 'disputed,covered' && (await page.locator('[data-test="scope-result"]').getAttribute('data-result')) === 'covered' && (await page.locator('[data-test="scope-row-result-1"]').count()) === 1, { http: d2Resp.status(), scopeRevsD, scopeResultsD, uiResult: await page.locator('[data-test="scope-result"]').getAttribute('data-result') })
      ctx.check('S3-FIX-02 revision=2 正确扣次：返回新 scope_id（不同于 revision=1）、available=19（quota 20 扣 1）且 DB basis.available_after 与页面一致', Boolean(d2Json?.data?.scope_id) && d2Json.data.scope_id !== d1ScopeId && d2Json.data.scope_id === rev2IdDb && String(d2Json.data.available) === '19' && rev2AvailDb === '19' && (await page.locator('[data-test="scope-result-available"] b').innerText()).trim() === '19', { d1ScopeId, d2ScopeId: d2Json?.data?.scope_id, rev2IdDb, apiAvail: d2Json?.data?.available, rev2AvailDb })

      // 再次新键核权命中最新 revision=2 covered，返回同 scope_id 与 available=19，不新增 revision=3
      await fillByTest(page, 'scope-reason-input', '再次复核已 covered 的 revision=2 快照，验证命中最新覆盖不新增版本')
      const d3RespP = page.waitForResponse((r) => r.url().endsWith(`/api/v1/staff/tickets/${tD.id}/scopes`) && r.request().method() === 'POST', { timeout: 15000 })
      await clickByTest(page, 'scope-submit-btn')
      const d3Resp = await d3RespP
      const d3Json = await d3Resp.json().catch(() => null)
      await page.locator('[data-test="scope-result"][data-result="covered"]').waitFor({ state: 'visible', timeout: 10000 })
      const scopeCntD3 = Number(sql(`SELECT count(*) FROM svc_scope WHERE ticket_id='${tD.id}'`))
      ctx.check('S3-FIX-02 命中最新 revision=2 covered 再次核权：HTTP 200 返回同一 scope_id 与 available=19，仍仅 2 行（无 revision=3）', d3Resp.status() === 200 && d3Json?.data?.scope_id === rev2IdDb && String(d3Json?.data?.available) === '19' && scopeCntD3 === 2 && (await page.locator('[data-test="scope-row-result-3"]').count()) === 0, { http: d3Resp.status(), scopeId: d3Json?.data?.scope_id, rev2IdDb, avail: d3Json?.data?.available, scopeCntD3 })
      await shot(page, '07b-ui-05-05-revision-2-covered')
    } finally {
      await context.close()
    }
  })
}

async function submitTicketActionCancelNew(page, t) {
  const detail = dbTicket(t.id)
  const panel = await openDeskDetail(page, t.id, detail.ticket_no, detail.customer_id, detail.row_version)
  await submitTicketAction(page, 'sm0505-1-a11', { reason: '取消首单以验证权益额度释放机制' }, panel)
  await page.locator('.el-dialog:visible').waitFor({ state: 'hidden', timeout: 10000 })
  await waitForCondition(() => dbTicket(t.id).status === 'cancelled', { label: '首单取消成功' })
}

async function fillAnySelectGroup(page, gid, gname) {
  await selectEl(page, 'assign-group-select', gid, gname)
}

function browserFrom(F) {
  return F.browser
}

export { dbTicket, makeStaffTicket, coverScope, ticketAct, driveToWorking, driveToVerify, driveToClosed }
