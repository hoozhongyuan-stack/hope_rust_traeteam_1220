/**
 * B3 S3 员工端工单 E2E 场景（第二批：UI-05-07 处理、UI-05-08 时限、自动关闭 Worker、UI-05-09 团队、UI-05-10 模板）。
 */
import {
  ENV,
  SHOT_DIR,
  api,
  apiOrThrow,
  uiLogin,
  realmLogin,
  fillByTest,
  clickByTest,
  chooseRadio,
  fillAny,
  setElCheckbox,
  fillSmartSelectOrInput,
  submitTicketAction,
  countExportButtons,
  shot,
  sql,
  escapeSql,
  waitForCondition,
} from './e2e-b3-ticket-helpers.mjs'
import { makeStaffTicket, coverScope, ticketAct, submitSolutionApi, portalFeedback, driveToWorking, driveToVerify } from './e2e-b3-ticket-fixtures.mjs'

function dbTicket(id) {
  return JSON.parse(sql(`SELECT jsonb_build_object('id', id, 'ticket_no', ticket_no, 'status', status, 'priority', priority, 'row_version', row_version, 'owner_id', owner_id) FROM svc_ticket WHERE id = '${escapeSql(id)}'`))
}

export function serviceSecondsBetween(startMs, endMs, h0, h1) {
  const startBj = new Date(startMs + 8 * 3600_000)
  startBj.setUTCHours(0, 0, 0, 0)
  let total = 0
  for (let d = 0; d < 45; d++) {
    const dayUtcMidnightMs = startBj.getTime() - 8 * 3600_000 + d * 86_400_000
    const dow = new Date(dayUtcMidnightMs + 8 * 3600_000).getUTCDay()
    if (dow >= 1 && dow <= 5) {
      const ws = dayUtcMidnightMs + h0 * 3600_000
      const we = dayUtcMidnightMs + h1 * 3600_000
      const ov = Math.max(0, Math.min(endMs, we) - Math.max(startMs, ws))
      total += ov / 1000
    }
    if (dayUtcMidnightMs > endMs + 86_400_000) break
  }
  return Math.round(total)
}

function fmtExpectedBeijing(isoStr) {
  if (!isoStr) return '—'
  const d = new Date(isoStr)
  const shifted = new Date(d.getTime() + 8 * 3600_000)
  const iso = shifted.toISOString()
  return `${iso.slice(0, 10)} ${iso.slice(11, 19)}（北京）`
}

// —— B3-S3-OBS-01 跨服务小时夹具辅助：严格镜像后端 sla.rs CalendarSnapshot（支持 timezone / week_plan / exceptions）——
function calOffsetMs(tz) {
  const t = String(tz || '').trim().toLowerCase()
  if (t.includes('shanghai') || t.includes('chongqing') || t.includes('beijing') || t.includes('prc') || t.includes('utc+8') || t.includes('gmt+8')) return 8 * 3600_000
  if (t.includes('utc')) return 0
  return 8 * 3600_000
}

function hmToMs(hm) {
  const [h, m] = String(hm || '00:00').split(':').map(Number)
  return ((h || 0) * 60 + (m || 0)) * 60_000
}

function calendarShiftsMs(cal, localDay0Ms) {
  const dateKey = new Date(localDay0Ms).toISOString().slice(0, 10)
  const jsDow = new Date(localDay0Ms).getUTCDay()
  const isoWd = jsDow === 0 ? 7 : jsDow
  const ex = cal?.exceptions?.[dateKey]
  let raw
  if (ex) {
    if (!ex.is_workday) return []
    raw = ex.shifts || cal.week_plan || []
  } else {
    raw = (cal?.week_plan || []).filter((s) => Number(s.weekday) === isoWd)
  }
  const off = calOffsetMs(cal?.timezone)
  return raw
    .map((s) => [localDay0Ms - off + hmToMs(s.start), localDay0Ms - off + hmToMs(s.end)])
    .filter(([s, e]) => e > s)
}

function requireCalendar(cal) {
  if (!cal || !Array.isArray(cal.week_plan)) throw new Error('calendar snapshot 缺少 week_plan（须传 ClockSnapshot.calendar 而非外层 ClockSnapshot）')
  return cal
}

function snapshotServiceSecondsBetween(rawCal, startMs, endMs) {
  const cal = requireCalendar(rawCal)
  if (!(endMs > startMs)) return 0
  const off = calOffsetMs(cal.timezone)
  const dayStart = Math.floor((startMs + off) / 86_400_000) * 86_400_000
  const dayEnd = Math.floor((endMs + off) / 86_400_000) * 86_400_000
  let total = 0
  for (let d = dayStart; d <= dayEnd; d += 86_400_000) {
    for (const [s, e] of calendarShiftsMs(cal, d)) {
      const a = Math.max(s, startMs)
      const b = Math.min(e, endMs)
      if (b > a) total += Math.floor((b - a) / 1000)
    }
  }
  return total
}

/** 从 endMs 往前回推 serviceSeconds 个服务秒的起点（把停表区段起点前移到「2 个服务小时前」，跨午休/夜间/周末仍精确等于 2 服务小时）。 */
function snapshotSubtractServiceSeconds(rawCal, endMs, serviceSeconds) {
  const cal = requireCalendar(rawCal)
  const off = calOffsetMs(cal?.timezone)
  const dayEnd = Math.floor((endMs + off) / 86_400_000) * 86_400_000
  let remaining = serviceSeconds
  let cursor = endMs
  for (let d = dayEnd; d > dayEnd - 4000 * 86_400_000; d -= 86_400_000) {
    const shifts = calendarShiftsMs(cal, d).slice().reverse()
    for (const [s, e] of shifts) {
      const segEnd = Math.min(e, cursor)
      if (segEnd <= s) continue
      const availSec = (segEnd - s) / 1000
      if (remaining <= availSec) return Math.round(segEnd - remaining * 1000)
      remaining -= availSec
      cursor = s
    }
  }
  return Math.round(endMs - serviceSeconds * 1000)
}

function resolveClockFull(ticketId) {
  return JSON.parse(sql(`SELECT jsonb_build_object(
    'id', id, 'status', status, 'started_at', started_at, 'spent_seconds', spent_seconds,
    'warn_at', warn_at, 'due_at', due_at, 'breach_at', breach_at, 'calendar_snapshot', calendar_snapshot
  ) FROM svc_clock WHERE ticket_id='${escapeSql(ticketId)}' AND clock_type='resolve' ORDER BY round_no DESC, revision DESC LIMIT 1`))
}

function slaAlertTodoCount(ticketId) {
  return Number(sql(`SELECT count(*) FROM desk_todo WHERE object_type='svc_ticket' AND object_id='${escapeSql(ticketId)}' AND node_key IN ('svc_resolve_breach','svc_resolve_warn')`))
}

async function portalRowVersion(ctx, ticketId) {
  const d = await apiOrThrow(ctx, 'GET', `/api/v1/portal/tickets/${ticketId}`)
  return Number(d.row_version)
}

export async function registerStaffScenariosB(runScenario, F, D) {
  const catBug = F.defs.catBug
  const custA = F.customers.custA

  await runScenario('S-STF-UI07-MSG-WL', 'UI-05-07 处理与解决（上）：公开回复与内部备注分栏、首响钟停止、工时重叠 422 与本地拦截、远程授权展示', {
    uiCodes: ['UI-05-07'],
    kind: '页面主流程/沟通与工时',
  }, async (ctx) => {
    const t = await driveToWorking(F, {
      title: `处理台沟通工时-${F.runTag}`,
      categoryId: catBug.id,
      contractId: F.contracts.cStd.contractId,
      lineId: F.contracts.cStd.lineId,
      ownerCtx: F.ctx.svc,
      ownerEmpId: F.emp.svc,
      groupId: F.defs.g1.id,
    })
    const secret = `INTERNAL_SECRET_内部排查底价线索_${F.runTag}`
    const pubText = `对客公开进展：已复现问题并开始处理（${F.runTag}）`
    const { context, page } = await uiLogin(F.browser, { login: 'svc01' })
    try {
      await page.goto(`${ENV.uiBase}/service/processing?ticketId=${t.id}`, { waitUntil: 'networkidle' })
      await page.locator('[data-test="reply-submit-btn"]').waitFor({ state: 'visible' })

      // 空内容本地拦截
      await chooseRadio(page, 'reply-visibility', '内部备注')
      await fillByTest(page, 'reply-body', '   ')
      const m0 = page.__reqLog.writes.filter((w) => w.url.includes('/messages')).length
      await clickByTest(page, 'reply-submit-btn')
      await page.locator('[data-test="reply-local-errors"]').waitFor({ state: 'visible' })
      const m1 = page.__reqLog.writes.filter((w) => w.url.includes('/messages')).length
      ctx.check('空消息内容本地拦截且零写请求发出', m1 === m0)

      // 内部备注
      await fillByTest(page, 'reply-body', secret)
      await clickByTest(page, 'reply-submit-btn')
      await page.locator('[data-test="reply-result"]').waitFor({ state: 'visible', timeout: 10000 })
      await page.locator(`[data-test="proc-internal-stream"]`).getByText(secret, { exact: false }).first().waitFor({ state: 'visible', timeout: 8000 })
      const pubHasSecret = (await page.locator('[data-test="proc-public-stream"]').innerText()).includes(secret)
      ctx.check('内部备注写入成功显示 reply-result，出现在内部流且不出现在对客公开流', !pubHasSecret)
      ctx.check('内部备注行使用独立 proc-internal-msg-* 标识且带 internal 标记', (await page.locator('[data-test="proc-internal-stream"] [data-test^="proc-internal-msg-"]').count()) >= 1)

      // 对客公开回复（停止首响钟）
      await chooseRadio(page, 'reply-visibility', '对客公开回复')
      await fillByTest(page, 'reply-body', pubText)
      await clickByTest(page, 'reply-submit-btn')
      await page.locator('[data-test="reply-result"]').waitFor({ state: 'visible', timeout: 10000 })
      await page.locator('[data-test="proc-public-stream"]').getByText(pubText, { exact: false }).first().waitFor({ state: 'visible', timeout: 8000 })
      const replyClockStatus = sql(`SELECT status FROM svc_clock WHERE ticket_id='${t.id}' AND clock_type='reply' ORDER BY revision DESC LIMIT 1`)
      ctx.check('公开回复进入对客流，有效首响说明使首响钟停止（status=stopped）', replyClockStatus === 'stopped', { replyClockStatus })
      await shot(page, '08-ui-05-07-public-internal-streams')

      // 工时登记 + 重叠 422 05_010_WORKLOG_OVERLAP + 本地时间倒序拦截
      // 注意：后端重叠校验按 employee_id 跨单判断；须显式选取 svc01 在 DB 中无重叠的过去时段，避免同隔离库历史轮次残留工时干扰
      const fmtLocal = (ms) => new Date(ms + 8 * 3600_000).toISOString().slice(0, 16)
      let startMs = Date.now() - 26 * 3600_000
      for (let tries = 0; tries < 200; tries++) {
        const sIso = fmtLocal(startMs)
        const eIso = fmtLocal(startMs + 20 * 60_000)
        const clash = Number(sql(`SELECT count(*) FROM svc_worklog WHERE employee_id='${F.emp.svc}' AND starts_at < '${eIso}:00+08' AND ends_at > '${sIso}:00+08'`))
        if (clash === 0) break
        startMs -= 90 * 60_000
      }
      const wStart = fmtLocal(startMs)
      const wEnd = fmtLocal(startMs + 20 * 60_000)
      ctx.fixture(`选定 svc01 无重叠工时区间（北京时间）${wStart} ～ ${wEnd}，避免跨轮次残留工时导致首条误触重叠`)
      await fillByTest(page, 'wl-start', wStart)
      await fillByTest(page, 'wl-end', wEnd)
      await fillByTest(page, 'wl-content', '分析消息队列消费偏移量异常根因并复现')
      await clickByTest(page, 'worklog-submit-btn')
      await waitForCondition(() => Number(sql(`SELECT count(*) FROM svc_worklog WHERE ticket_id='${t.id}'`)) === 1, { label: '首条工时落库' })
      ctx.check('首条工时登记成功并写入数据库', true)

      await fillByTest(page, 'wl-start', wStart)
      await fillByTest(page, 'wl-end', wEnd)
      await fillByTest(page, 'wl-content', '与上一段完全相同时间区间的重复工时')
      await clickByTest(page, 'worklog-submit-btn')
      await page.locator('[data-test="ticket-error"][data-error-code="05_010_WORKLOG_OVERLAP"]:visible').waitFor({ state: 'visible', timeout: 10000 })
      const wlCountAfterOverlap = Number(sql(`SELECT count(*) FROM svc_worklog WHERE ticket_id='${t.id}'`))
      ctx.check('重叠工时被服务端 422 05_010_WORKLOG_OVERLAP 拒绝且未重复落库、不误触 412（工时后版本已刷新）', wlCountAfterOverlap === 1 && (await page.locator('[data-test="ticket-error"]:visible').getAttribute('data-error-kind')) === '' && !(await page.locator('[data-test="ticket-conflict-412"]:visible').isVisible().catch(() => false)), { wlCountAfterOverlap, title: await page.locator('[data-test="ticket-error"]:visible').innerText().then((s) => s.slice(0, 120)) })

      await fillByTest(page, 'wl-start', '2026-12-20T18:00')
      await fillByTest(page, 'wl-end', '2026-12-20T10:00')
      const wl0 = page.__reqLog.writes.filter((w) => w.url.includes('/worklogs')).length
      await clickByTest(page, 'worklog-submit-btn')
      await page.locator('[data-test="worklog-local-errors"]').waitFor({ state: 'visible' })
      const wl1 = page.__reqLog.writes.filter((w) => w.url.includes('/worklogs')).length
      ctx.check('工时结束早于开始被本地校验拦截且零请求发出', wl1 === wl0, await page.locator('[data-test="worklog-local-errors"]').innerText())
      ctx.check('UI-05-07 无导出按钮', (await countExportButtons(page)).length === 0)
    } finally {
      await context.close()
    }

    // 门户提交远程协助授权 → UI-05-07 远程授权只读表同步可见（为门户远程场景交叉验证）
    const startIso = new Date(Date.now() + 10 * 60_000).toISOString()
    const endIso = new Date(Date.now() + 70 * 60_000).toISOString()
    const rr = await api(F.ctx.custAdmin, 'POST', `/api/v1/portal/tickets/${t.id}/remote-grants`, {
      body: { employee_id: F.emp.svc, env_id: crypto.randomUUID(), scope: ['查看应用日志（只读）', '重启应用服务'], starts_at: startIso, ends_at: endIso },
      version: Number((await apiOrThrow(F.ctx.custAdmin, 'GET', `/api/v1/portal/tickets/${t.id}`)).row_version),
    })
    ctx.check('门户远程授权 API 受理成功（供处理台只读表核验）', rr.status === 200, { status: rr.status, body: rr.text.slice(0, 200) })
    const { context: c2, page: p2 } = await uiLogin(F.browser, { login: 'svc01' })
    try {
      await p2.goto(`${ENV.uiBase}/service/processing?ticketId=${t.id}`, { waitUntil: 'networkidle' })
      await p2.locator('[data-test="remote-table"]').waitFor({ state: 'visible' })
      await p2.waitForFunction(() => document.querySelector('[data-test="remote-table"]')?.querySelectorAll('tbody tr').length >= 1)
      ctx.check('UI-05-07 远程授权只读表显示已授权记录（只读不提供撤销假按钮）', (await p2.locator('[data-test="remote-table"] tbody tr').count()) >= 1)
      await shot(p2, '09-ui-05-07-remote-table')
    } finally {
      await c2.close()
    }
  })

  await runScenario('S-STF-UI07-SOL-PAUSE', 'UI-05-07 解决方案与 A03 索取信息：校验、提交 close_due、合同不允许暂停 409、允许暂停 input→门户补充恢复 working、manual_confirm 不自动关闭', {
    uiCodes: ['UI-05-07'],
    kind: '页面主流程/方案与暂停',
  }, async (ctx) => {
    // A. 普通合同方案提交 + close_due 3 工作日（标准日历 09:00–18:00）
    const tSol = await driveToWorking(F, {
      title: `方案提交流程-${F.runTag}`,
      categoryId: catBug.id,
      contractId: F.contracts.cStd.contractId,
      lineId: F.contracts.cStd.lineId,
      ownerCtx: F.ctx.svc,
      ownerEmpId: F.emp.svc,
      groupId: F.defs.g1.id,
      priorityUrgency: '普通',
    })
    const { context, page } = await uiLogin(F.browser, { login: 'svc01' })
    try {
      await page.goto(`${ENV.uiBase}/service/processing?ticketId=${tSol.id}`, { waitUntil: 'networkidle' })
      await page.locator('[data-test="solution-submit-btn"]').waitFor({ state: 'visible' })
      const s0 = page.__reqLog.writes.filter((w) => w.url.includes('/solutions')).length
      await clickByTest(page, 'solution-submit-btn')
      await page.locator('[data-test="solution-local-errors"]').waitFor({ state: 'visible' })
      const s1 = page.__reqLog.writes.filter((w) => w.url.includes('/solutions')).length
      ctx.check('方案三项（根因/方案/验证）为空本地拦截且零请求', s1 === s0)

      await fillByTest(page, 'sol-cause', '缓存索引未随配置版本失效导致旧规则命中')
      await fillByTest(page, 'sol-solution', '已发布配置热更新失效补丁并强制刷新全节点缓存')
      await fillByTest(page, 'sol-verification', '已通过灰度 2 小时观察错误率为 0 且抽样比对一致')
      await clickByTest(page, 'solution-submit-btn')
      await page.locator('[data-test="solution-success"]').waitFor({ state: 'visible', timeout: 12000 })
      const closeDueText = await page.locator('[data-test="solution-close-due"]').innerText()
      const solDb = JSON.parse(sql(`SELECT jsonb_build_object('id', id, 'close_due', close_due, 'proposed_at', proposed_at) FROM svc_solution WHERE ticket_id='${tSol.id}' ORDER BY round_no DESC LIMIT 1`))
      const expClose = solDb.close_due ? fmtExpectedBeijing(solDb.close_due) : '—'
      ctx.check('方案提交成功（status=verify）且页面 close_due 北京时间与数据库一致', dbTicket(tSol.id).status === 'verify' && closeDueText.includes(expClose) && closeDueText.includes('（北京）'), { closeDueText, expClose })
      const svcSec = serviceSecondsBetween(new Date(solDb.proposed_at).getTime(), new Date(solDb.close_due).getTime(), 9, 18)
      ctx.check('标准合同 P3 close_due 精确等于 3 个工作日（09:00–18:00）', svcSec === 3 * 9 * 3600, { serviceHours: svcSec / 3600 })
      await shot(page, '10-ui-05-07-solution-close-due')
    } finally {
      await context.close()
    }

    // B. 合同未开启 allow_pause：A03 被服务端 409 拒绝且不转态
    const tNoPause = await driveToWorking(F, {
      title: `禁暂停合同样本-${F.runTag}`,
      categoryId: catBug.id,
      contractId: F.contracts.cStd.contractId,
      lineId: F.contracts.cStd.lineId,
      ownerCtx: F.ctx.svc,
      ownerEmpId: F.emp.svc,
      groupId: F.defs.g1.id,
    })
    const noPauseA03 = await D.act(F.ctx.svc, tNoPause.id, 'sm0505-1-a03', { reason: '验证不允许暂停合同拒绝 A03' })
    ctx.check('未开启 allow_pause 的合同调用 A03 被服务端 409 拒绝，工单仍为 working', noPauseA03.status === 409 && dbTicket(tNoPause.id).status === 'working', { http: noPauseA03.status, code: noPauseA03.json?.code, msg: noPauseA03.json?.message })

    // C. allow_pause=true + manual_confirm=true 合同：A03 → input → 门户补充恢复 → manual_confirm 方案 close_due 为空
    const tPause = await driveToWorking(F, {
      title: `暂停与人工确认合同-${F.runTag}`,
      categoryId: catBug.id,
      contractId: F.contracts.cPause.contractId,
      lineId: F.contracts.cPause.lineId,
      ownerCtx: F.ctx.svc,
      ownerEmpId: F.emp.svc,
      groupId: F.defs.g1.id,
    })
    const { context: c3, page: p3 } = await uiLogin(F.browser, { login: 'svc01' })
    try {
      await p3.goto(`${ENV.uiBase}/service/processing?ticketId=${tPause.id}`, { waitUntil: 'networkidle' })
      const card = p3.locator('[data-test="proc-ticket-card"]').first()
      await card.locator('[data-test="ticket-act-sm0505-1-a03"]').waitFor({ state: 'visible', timeout: 10000 })
      await submitTicketAction(p3, 'sm0505-1-a03', { reason: '请客户补充故障时段完整日志与运行环境参数' }, card)
      await p3.locator('.el-dialog:visible').waitFor({ state: 'hidden', timeout: 10000 })
      await waitForCondition(() => dbTicket(tPause.id).status === 'input', { label: 'A03 后进入 input' })
      const clockPaused = sql(`SELECT status FROM svc_clock WHERE ticket_id='${tPause.id}' AND clock_type='resolve' ORDER BY revision DESC LIMIT 1`)
      const openPauses = Number(sql(`SELECT count(*) FROM svc_pause p JOIN svc_clock c ON c.id = p.clock_id WHERE c.ticket_id='${tPause.id}' AND p.ends_at IS NULL`))
      ctx.check('UI 点击 A03 后工单进入 input，解决钟暂停且生成未结束暂停区段', clockPaused === 'paused' && openPauses >= 1, { clockPaused, openPauses })

      // 门户查看显示待补充提示，提交补充后自动恢复 working 并结束暂停区段
      await p3.context().close().catch(() => {})
      const pc = await realmLogin(F.browser, { realm: 'customer', login: F.members.custadmin.login, siteId: F.sites.siteA })
      const pp = await pc.newPage()
      const webBase = ENV.webBase
      await pp.goto(`${webBase}/portal/tickets/${tPause.id}`, { waitUntil: 'networkidle' })
      await pp.locator('[data-test="portal-input-hint"]').waitFor({ state: 'visible', timeout: 10000 })
      ctx.check('客户门户 UI-05-03 显示「待补充/输入资料」提示（portal-input-hint）', true)
      await pp.locator('[data-test="portal-kind-supplement"]').check()
      await pp.locator('[data-test="portal-message-body"]').fill('已补充完整日志与环境信息，请继续排查处理。')
      await pp.locator('[data-test="portal-message-submit"]').click()
      await pp.locator('[data-test="portal-action-success"]').waitFor({ state: 'visible', timeout: 12000 })
      await waitForCondition(() => dbTicket(tPause.id).status === 'working', { label: '客户补充后恢复 working' })
      const closedPauses = Number(sql(`SELECT count(*) FROM svc_pause p JOIN svc_clock c ON c.id = p.clock_id WHERE c.ticket_id='${tPause.id}' AND p.ends_at IS NOT NULL`))
      const clockAfterResume = sql(`SELECT status FROM svc_clock WHERE ticket_id='${tPause.id}' AND clock_type='resolve' ORDER BY revision DESC LIMIT 1`)
      ctx.check('客户补充材料后自动恢复 working、暂停区段关闭且解决钟恢复计时', closedPauses >= 1 && clockAfterResume === 'running', { closedPauses, clockAfterResume })
      await pp.screenshot({ path: `${SHOT_DIR}/11-portal-input-resumed.png` })
      await pc.close()

      // 重新打开员工 UI 提交 manual_confirm 方案 → close_due 为 null 显示 —
      const { context: c4, page: p4 } = await uiLogin(F.browser, { login: 'svc01' })
      try {
        await p4.goto(`${ENV.uiBase}/service/processing?ticketId=${tPause.id}`, { waitUntil: 'networkidle' })
        await p4.locator('[data-test="sol-cause"]').waitFor({ state: 'visible' })
        await fillByTest(p4, 'sol-cause', '客户特定环境参数未适配导致边界计算偏差')
        await fillByTest(p4, 'sol-solution', '已针对该环境参数发布兼容配置并热加载生效')
        await fillByTest(p4, 'sol-verification', '客户环境镜像回归测试通过，须由客户人工确认后关闭')
        await clickByTest(p4, 'solution-submit-btn')
        await p4.locator('[data-test="solution-success"]').waitFor({ state: 'visible', timeout: 12000 })
        const cdTxt = await p4.locator('[data-test="solution-close-due"]').innerText()
        const mcDue = sql(`SELECT close_due IS NULL FROM svc_solution WHERE ticket_id='${tPause.id}' ORDER BY round_no DESC LIMIT 1`)
        ctx.check('manual_confirm=true 合同方案 close_due 为 NULL（页面显示 —），禁止自动关闭', mcDue === 't' && cdTxt.includes('—'), { cdTxt, mcDue })
        ctx.fixture('对 manual_confirm=true 样本强制 SQL 写入过去 close_due，专门验证 Worker eligible_auto_close 的 manual_confirm 硬拦截')
        sql(`UPDATE svc_solution SET close_due = now() - interval '2 minutes' WHERE ticket_id='${tPause.id}' AND round_no = (SELECT MAX(round_no) FROM svc_solution WHERE ticket_id='${tPause.id}')`)
        await new Promise((r) => setTimeout(r, 6000))
        const mcAfter = sql(`SELECT COALESCE(close_type, 'null') FROM svc_solution WHERE ticket_id='${tPause.id}' ORDER BY round_no DESC LIMIT 1`)
        ctx.check('manual_confirm=true 工单即使强制 close_due 到期，真实 Worker 仍不自动关闭（保持 verify 且不写 close_type）', dbTicket(tPause.id).status === 'verify' && mcAfter === 'null', { status: dbTicket(tPause.id).status, closeType: mcAfter })
      } finally {
        await c4.close()
      }
    } catch (e) {
      await p3.context().close().catch(() => {})
      throw e
    }

    // D. B3-S3-OBS-01：暂停跨 2 个服务小时——spent_seconds 不累计、due_at 冻结，恢复后按剩余服务时限顺延；停表期 Worker 不误超时/不预警
    const tPauseObs = await driveToWorking(F, {
      title: `OBS01暂停跨2服务小时-${F.runTag}`,
      categoryId: catBug.id,
      contractId: F.contracts.cPause.contractId,
      lineId: F.contracts.cPause.lineId,
      ownerCtx: F.ctx.svc,
      ownerEmpId: F.emp.svc,
      groupId: F.defs.g1.id,
    })
    const a03Obs = await D.act(F.ctx.svc, tPauseObs.id, 'sm0505-1-a03', { reason: 'B3-S3-OBS-01 暂停跨2服务小时验证' })
    const cPause0 = resolveClockFull(tPauseObs.id)
    const calP = cPause0.calendar_snapshot.calendar
    const targetSecP = Number(calP?.rule?.resolve_minutes || 480) * 60
    const spentP0 = Number(cPause0.spent_seconds)
    const dueP0Ms = new Date(cPause0.due_at).getTime()
    const segP0Sec = snapshotServiceSecondsBetween(calP, new Date(cPause0.started_at).getTime(), dueP0Ms)
    const openPauseP0 = Number(sql(`SELECT count(*) FROM svc_pause WHERE clock_id='${cPause0.id}' AND kind='input' AND ends_at IS NULL`))
    ctx.check('B3-S3-OBS-01 暂停起点：A03 后解决钟 paused、spent_seconds 落库冻结、due_at 精确对应剩余服务时限（目标-已耗）且存在进行中 input 暂停区段',
      a03Obs.status === 200 && cPause0.status === 'paused' && segP0Sec === targetSecP - spentP0 && openPauseP0 === 1,
      { status: cPause0.status, spentP0, targetSecP, segP0Sec, openPauseP0 })

    ctx.fixture('B3-S3-OBS-01 暂停跨 2 服务小时用 SQL 夹具将本段 started_at 与 svc_pause.starts_at 同步前移至按本钟日历反推的 2 服务小时前（服务秒恰为 7200s，夜间/非服务时段不混入已耗），并仅将 warn_at/due_at 推至过期验证 Worker；暂停恢复由真实门户补充接口完成')
    const pauseStartMs = snapshotSubtractServiceSeconds(calP, Date.now(), 7200)
    const pauseStartIso = new Date(pauseStartMs).toISOString()
    const todosP0 = slaAlertTodoCount(tPauseObs.id)
    sql(`UPDATE svc_clock SET started_at='${pauseStartIso}', warn_at=now() - interval '2 minutes', due_at=now() + interval '2 hours' WHERE id='${cPause0.id}';
         UPDATE svc_pause SET starts_at='${pauseStartIso}' WHERE clock_id='${cPause0.id}' AND ends_at IS NULL;`)
    const dueWin1Ms = new Date(sql(`SELECT due_at FROM svc_clock WHERE id='${cPause0.id}'`)).getTime()
    await new Promise((r) => setTimeout(r, 4500)) // 真实 Worker 间隔 2s，覆盖 >=2 个周期
    const cPauseW1 = resolveClockFull(tPauseObs.id)
    ctx.check('B3-S3-OBS-01 暂停跨 2 服务小时且 warn_at 已过：spent_seconds 冻结不变、Worker 不写 breach_at 且不生成 svc_resolve_warn/breach 待办、不改写 due_at',
      cPauseW1.status === 'paused' && Number(cPauseW1.spent_seconds) === spentP0 && !cPauseW1.breach_at && new Date(cPauseW1.due_at).getTime() === dueWin1Ms && slaAlertTodoCount(tPauseObs.id) === todosP0,
      { spentBefore: spentP0, spentAfter: cPauseW1.spent_seconds, breachAt: cPauseW1.breach_at, todos: slaAlertTodoCount(tPauseObs.id), todosBefore: todosP0 })

    const duePastSec = Math.floor((Date.now() - 90_000) / 1000) * 1000
    const duePastIso = new Date(duePastSec).toISOString()
    sql(`UPDATE svc_clock SET due_at='${duePastIso}' WHERE id='${cPause0.id}'`)
    await new Promise((r) => setTimeout(r, 4500))
    const cPauseW2 = resolveClockFull(tPauseObs.id)
    ctx.check('B3-S3-OBS-01 暂停跨 2 服务小时且 due_at 已过：Worker 多周期仍不写 breach_at、不改写冻结 due_at、不生成升级待办',
      cPauseW2.status === 'paused' && Number(cPauseW2.spent_seconds) === spentP0 && !cPauseW2.breach_at && new Date(cPauseW2.due_at).getTime() === duePastSec && slaAlertTodoCount(tPauseObs.id) === todosP0,
      { status: cPauseW2.status, breachAt: cPauseW2.breach_at, dueAtMs: new Date(cPauseW2.due_at).getTime(), duePastSec, todos: slaAlertTodoCount(tPauseObs.id) })

    const { context: cObsP, page: pObsP } = await uiLogin(F.browser, { login: 'svc01' })
    try {
      await pObsP.goto(`${ENV.uiBase}/service/sla`, { waitUntil: 'networkidle' })
      await pObsP.locator('[data-test="sla-clock-table"]').waitFor({ state: 'visible' })
      await fillAny(pObsP, 'sla-status-filter', 'paused', '已暂停')
      await clickByTest(pObsP, 'sla-apply-filter')
      await pObsP.waitForLoadState('networkidle').catch(() => {})
      await pObsP.waitForTimeout(800)
      const expDuePText = fmtExpectedBeijing(cPauseW2.due_at)
      const rowP = pObsP.locator('[data-test="sla-clock-table"] tbody tr').filter({ hasText: expDuePText }).filter({ has: pObsP.locator('[data-test="sla-stage-paused"]') }).first()
      const dueNoteP = await pObsP.locator(`[data-test="sla-due-note-${cPause0.id}"]`).innerText().catch(() => '')
      const rowPText = (await rowP.count()) ? await rowP.innerText() : ''
      const policyP = await pObsP.locator('[data-test="sla-policy-note"]').innerText()
      ctx.check('B3-S3-OBS-01 UI-05-08 暂停行显示暂停阶段与停表冻结剩余提示，due_at 已过也不误报“已超过服务时限”，策略说明含统一时间账户口径',
        (await rowP.count()) >= 1 && rowPText.includes('等资料暂停中') && dueNoteP.includes('停表冻结') && !rowPText.includes('已超过服务时限') && policyP.includes('统一时间账户'),
        { rowFound: await rowP.count(), dueNoteP, rowPText: rowPText.slice(0, 200) })
      await shot(pObsP, '11b-ui-05-08-paused-frozen-obs01')
    } finally {
      await cObsP.close()
    }

    const supObs = await api(F.ctx.custAdmin, 'POST', `/api/v1/portal/tickets/${tPauseObs.id}/messages`, {
      body: { kind: 'supplement', body: 'B3-S3-OBS-01 客户补充日志材料，恢复处理' },
      version: await portalRowVersion(F.ctx.custAdmin, tPauseObs.id),
    })
    const cPauseRes = resolveClockFull(tPauseObs.id)
    const pauseClosedP = JSON.parse(sql(`SELECT jsonb_build_object('starts_at', starts_at, 'ends_at', ends_at, 'excluded_seconds', excluded_seconds) FROM svc_pause WHERE clock_id='${cPause0.id}' AND kind='input' ORDER BY starts_at DESC LIMIT 1`))
    ctx.check('B3-S3-OBS-01 暂停跨 2 服务小时后补充恢复：接口 200、工单 working、解决钟 running 且 spent_seconds 恰等于暂停前已耗（保留前段且不累计暂停时段）',
      supObs.status === 200 && dbTicket(tPauseObs.id).status === 'working' && cPauseRes.status === 'running' && Number(cPauseRes.spent_seconds) === spentP0,
      { http: supObs.status, ticketStatus: dbTicket(tPauseObs.id).status, clockStatus: cPauseRes.status, spentBefore: spentP0, spentAfter: cPauseRes.spent_seconds })
    const dueResP = new Date(cPauseRes.due_at).getTime()
    const segResPSec = snapshotServiceSecondsBetween(calP, new Date(cPauseRes.started_at).getTime(), dueResP)
    ctx.check('B3-S3-OBS-01 暂停恢复后 due_at 无错位：从恢复时刻按剩余服务时限顺延（剩余服务秒=目标-已耗），且不早于原冻结 due_at',
      segResPSec === targetSecP - spentP0 && dueResP >= dueP0Ms,
      { dueP0Ms, dueResP, targetMinusSpent: targetSecP - spentP0, segResPSec })
    const exSecP = Number(pauseClosedP.excluded_seconds)
    const calcPauseSpanSec = snapshotServiceSecondsBetween(calP, new Date(pauseClosedP.starts_at).getTime(), new Date(pauseClosedP.ends_at).getTime())
    ctx.check('B3-S3-OBS-01 暂停区段 svc_pause 闭合且 excluded_seconds 无错位：ends_at 非空、excluded_seconds 等于区间真实服务秒且约为 2 个服务小时（7200s）',
      Boolean(pauseClosedP.ends_at) && Math.abs(exSecP - calcPauseSpanSec) <= 1 && Math.abs(exSecP - 7200) <= 15,
      { excludedSeconds: exSecP, calcPauseSpanSec, pauseClosedP })
  })

  await runScenario('S-STF-UI08-SLA', 'UI-05-08 服务时限监控：政策口径、优先级规则、80% 预警、Worker 超时升级幂等、暂停区段与合同日历优先精确计算', {
    uiCodes: ['UI-05-08'],
    kind: '页面主流程/SLA监控',
  }, async (ctx) => {
    // 1. 标准 P3 时钟快照精确核对（120 分钟首响 on 09:00–18:00）
    const tP3 = await makeStaffTicket(F.ctx.svc, { customerId: custA.id, contactId: custA.contactId, categoryId: catBug.id, title: `SLA标准P3首响-${F.runTag}`, urgency: '普通' })
    await D.cover(tP3.id, 'cStd')
    await D.act(F.ctx.svc, tP3.id, 'sm0505-1-a01')
    const replyClock = JSON.parse(sql(`SELECT jsonb_build_object('started_at', started_at, 'due_at', due_at, 'calendar_snapshot', calendar_snapshot) FROM svc_clock WHERE ticket_id='${tP3.id}' AND clock_type='reply' ORDER BY revision DESC LIMIT 1`))
    const replySvcSec = serviceSecondsBetween(new Date(replyClock.started_at).getTime(), new Date(replyClock.due_at).getTime(), 9, 18)
    ctx.check('标准日历 P3 首响时限精确为 120 服务分钟（工作日 09:00–18:00 内计算）', replySvcSec === 120 * 60, { replySvcSec })

    // 2. 合同专属日历与 SLA 合同（10:00–16:00，reply=60m，resolve=300m，auto_close_days=5）
    const tCal = await driveToWorking(F, {
      title: `SLA合同日历优先-${F.runTag}`,
      categoryId: catBug.id,
      contractId: F.contracts.cCal.contractId,
      lineId: F.contracts.cCal.lineId,
      ownerCtx: F.ctx.svc,
      ownerEmpId: F.emp.svc,
      groupId: F.defs.g1.id,
      priorityUrgency: '普通',
    })
    const calClock = JSON.parse(sql(`SELECT jsonb_build_object('started_at', started_at, 'due_at', due_at, 'spent_seconds', spent_seconds, 'calendar_snapshot', calendar_snapshot) FROM svc_clock WHERE ticket_id='${tCal.id}' AND clock_type='reply' ORDER BY revision DESC LIMIT 1`))
    const snap = calClock.calendar_snapshot
    const calSvcSec = serviceSecondsBetween(new Date(calClock.started_at).getTime(), new Date(calClock.due_at).getTime(), 10, 16)
    ctx.check('合同日历优先：时钟 calendar_snapshot 采用合同 10:00–16:00 日历与合同 SLA（reply=60m）', snap?.calendar?.week_plan?.[0]?.start === '10:00' && snap?.rule?.reply_minutes === 60 && snap?.rule?.contract_id === F.contracts.cCal.contractId && calSvcSec === 60 * 60, { start: snap?.calendar?.week_plan?.[0]?.start, replyMin: snap?.rule?.reply_minutes, calSvcSec })

    // 3. 正常 running / 80% warn / 超时 breach / 暂停 paused 四类时钟样本（临进页前造，确保在前 30 条内）
    const tWarn = await driveToWorking(F, { title: `SLA预警样本-${F.runTag}`, categoryId: catBug.id, contractId: F.contracts.cStd.contractId, lineId: F.contracts.cStd.lineId, ownerCtx: F.ctx.wk1, ownerEmpId: F.emp.wk1, groupId: F.defs.g1.id })
    sql(`UPDATE svc_clock SET warn_at = now() - interval '2 minutes', due_at = now() + interval '1 hour', spent_seconds = spent_seconds + 100 WHERE ticket_id = '${tWarn.id}' AND clock_type = 'resolve'`)

    const tBreach = await driveToWorking(F, { title: `SLA超时升级样本-${F.runTag}`, categoryId: catBug.id, contractId: F.contracts.cStd.contractId, lineId: F.contracts.cStd.lineId, ownerCtx: F.ctx.wk1, ownerEmpId: F.emp.wk1, groupId: F.defs.g1.id })
    sql(`UPDATE svc_clock SET warn_at = now() - interval '30 minutes', due_at = now() - interval '2 minutes' WHERE ticket_id = '${tBreach.id}' AND clock_type = 'resolve'`)
    // 真实 Worker 检测 due_at 已过 → 写 breach_at 并产生主管/值班 desk_todo 升级通知
    await waitForCondition(() => Number(sql(`SELECT count(*) FROM svc_clock WHERE ticket_id='${tBreach.id}' AND clock_type='resolve' AND breach_at IS NOT NULL`)) >= 1, { timeoutMs: 15000, label: '真实 hope-worker 标记 breach_at' })
    const breachRow = JSON.parse(sql(`SELECT jsonb_build_object('breach_at', breach_at, 'due_at', due_at, 'row_version', row_version) FROM svc_clock WHERE ticket_id='${tBreach.id}' AND clock_type='resolve'`))
    // 专指超时升级待办 node_key IN (svc_resolve_breach, svc_reply_breach)，排除派单待办 svc_assignment_pending；同时核对多接收人幂等不重复
    await new Promise((r) => setTimeout(r, 1000))
    const todosBefore = Number(sql(`SELECT count(*) FROM desk_todo WHERE object_id='${tBreach.id}' AND node_key IN ('svc_resolve_breach','svc_reply_breach')`))
    ctx.fixture('SLA 预警与超时样本通过 SQL 夹具推进 warn_at/due_at 到测试时刻；breach_at 与 desk_todo 升级通知由真实 hope-worker 生成')
    await new Promise((r) => setTimeout(r, 5000))
    const todosAfter = Number(sql(`SELECT count(*) FROM desk_todo WHERE object_id='${tBreach.id}' AND node_key IN ('svc_resolve_breach','svc_reply_breach')`))
    const breachAfter = sql(`SELECT row_version FROM svc_clock WHERE ticket_id='${tBreach.id}' AND clock_type='resolve'`)
    ctx.check('真实 Worker 超时标记 breach_at 并生成升级待办，后续多周期重跑不重复升级（幂等）', todosBefore >= 1 && todosAfter === todosBefore && breachAfter === String(breachRow.row_version), { todosBefore, todosAfter })

    const tPaused = await driveToWorking(F, { title: `SLA暂停区段样本-${F.runTag}`, categoryId: catBug.id, contractId: F.contracts.cPause.contractId, lineId: F.contracts.cPause.lineId, ownerCtx: F.ctx.svc, ownerEmpId: F.emp.svc, groupId: F.defs.g1.id })
    await D.act(F.ctx.svc, tPaused.id, 'sm0505-1-a03', { reason: '等待客户提供接口报文，进入暂停区段' })
    ctx.check('暂停样本处于 input 且暂停区段未结束', dbTicket(tPaused.id).status === 'input' && Number(sql(`SELECT count(*) FROM svc_pause p JOIN svc_clock c ON c.id = p.clock_id WHERE c.ticket_id='${tPaused.id}' AND p.ends_at IS NULL`)) >= 1)

    // 4. UI-05-08 页面核验
    const { context, page } = await uiLogin(F.browser, { login: 'svc01' })
    try {
      await page.goto(`${ENV.uiBase}/service/sla`, { waitUntil: 'networkidle' })
      await page.locator('[data-test="sla-clock-table"]').waitFor({ state: 'visible' })
      const policy = await page.locator('[data-test="sla-policy-note"]').innerText()
      ctx.check('SLA 策略说明覆盖 09:00–18:00、合同日历优先、80%、超时升级、3 工作日、manual_confirm、北京时间', ['09:00–18:00', '合同约定服务日历与时限优先', '80%', '3 个工作日', 'manual_confirm', '北京时间'].every((s) => policy.includes(s)))
      const ruleRows = await page.locator('[data-test="sla-rules-table"] tbody tr').count()
      ctx.check('分优先级 SLA 规则表展示 P1～P4 四档规则', ruleRows === 4, { ruleRows })
      await page.waitForTimeout(800)
      const stageCounts = {}
      for (const st of ['running', 'warn', 'breach', 'paused']) {
        stageCounts[st] = await page.locator(`[data-test="sla-stage-${st}"]`).count()
      }
      ctx.check('时钟列表呈现正常计时、80% 预警、已超时·升级主管、等资料暂停四种阶段标签', stageCounts.warn >= 1 && stageCounts.breach >= 1 && stageCounts.paused >= 1 && stageCounts.running >= 1, stageCounts)

      // UUIDv7 前 8 位在同批工单相同，须用「8位前缀 + 精确 due_at 北京秒级时刻」双条件唯一定位行
      const shortId = tBreach.id.slice(0, 8)
      const expBreachDue = fmtExpectedBeijing(sql(`SELECT due_at FROM svc_clock WHERE ticket_id='${tBreach.id}' AND clock_type='resolve' AND breach_at IS NOT NULL ORDER BY revision DESC LIMIT 1`))
      const bRow = page.locator('[data-test="sla-clock-table"] tbody tr').filter({ hasText: expBreachDue }).filter({ has: page.locator('[data-test="sla-stage-breach"]') }).first()
      if ((await bRow.count()) >= 1) {
        const rowText = await bRow.innerText()
        ctx.check('超时行显示北京时区截止时刻且为超时升级阶段（与数据库 due_at 转北京一致）', rowText.includes(expBreachDue) && rowText.includes(shortId), { rowText: rowText.slice(0, 180), expBreachDue })
        await bRow.click()
        await page.waitForTimeout(800)
        const pausesFiltered = await page.locator('[data-test="sla-pauses-table"]').isVisible()
        ctx.check('点击超时行触发按 clock_id 过滤暂停区段且面板正常加载', pausesFiltered)
      } else {
        ctx.check('超时时钟样本在当前列表首屏可精确匹配', false, `shortId=${shortId}, expBreachDue=${expBreachDue}`)
      }

      // 点击暂停样本时钟行（同样按前缀+due_at 精确匹配）→ 暂停区段表过滤为该时钟暂停记录
      const pShort = tPaused.id.slice(0, 8)
      const expPausedDue = fmtExpectedBeijing(sql(`SELECT due_at FROM svc_clock WHERE ticket_id='${tPaused.id}' AND clock_type='resolve' ORDER BY revision DESC LIMIT 1`))
      const pRow = page.locator('[data-test="sla-clock-table"] tbody tr').filter({ hasText: expPausedDue }).filter({ has: page.locator('[data-test="sla-stage-paused"]') }).first()
      if ((await pRow.count()) >= 1) {
        await pRow.click()
        await page.waitForTimeout(1000)
        const pauseRows = await page.locator('[data-test="sla-pauses-table"] tbody tr').count()
        const pauseText = await page.locator('[data-test="sla-pauses-table"]').innerText()
        ctx.check('暂停时钟的暂停区段表过滤展示该时钟北京开始时间与进行中状态', pauseRows >= 1 && pauseText.includes('进行中') && pauseText.includes('（北京）'), { pauseRows, pauseText: pauseText.slice(0, 220) })
      } else {
        ctx.check('暂停时钟样本在列表中可精确匹配', false, pShort)
      }

      // 5. B3-S3-OBS-01：等待客户（verifying）跨 2 个服务小时——spent_seconds 与 due_at 冻结无错位，退回后按剩余时限续计
      const tVerifyObs = await driveToWorking(F, {
        title: `OBS01等待客户跨2服务小时-${F.runTag}`,
        categoryId: catBug.id,
        contractId: F.contracts.cPause.contractId,
        lineId: F.contracts.cPause.lineId,
        ownerCtx: F.ctx.svc,
        ownerEmpId: F.emp.svc,
        groupId: F.defs.g1.id,
      })
      const solVObs = await submitSolutionApi(F.ctx.svc, tVerifyObs.id, 'OBS-01 已提交最终修复方案，等待客户确认')
      const cVerify0 = resolveClockFull(tVerifyObs.id)
      const calV = cVerify0.calendar_snapshot.calendar
      const targetSecV = Number(calV?.rule?.resolve_minutes || 480) * 60
      const spentV0 = Number(cVerify0.spent_seconds)
      const dueV0Ms = new Date(cVerify0.due_at).getTime()
      const segV0Sec = snapshotServiceSecondsBetween(calV, new Date(cVerify0.started_at).getTime(), dueV0Ms)
      const openPauseV0 = Number(sql(`SELECT count(*) FROM svc_pause WHERE clock_id='${cVerify0.id}' AND kind='verify' AND ends_at IS NULL`))
      ctx.check('B3-S3-OBS-01 等待客户起点：提交方案后工单 verify、解决钟 verifying 且 spent_seconds 结算前段、due_at 冻结对应剩余时限并单列 verify 暂停区段',
        Boolean(solVObs?.solution_id) && dbTicket(tVerifyObs.id).status === 'verify' && cVerify0.status === 'verifying' && segV0Sec === targetSecV - spentV0 && openPauseV0 === 1,
        { status: cVerify0.status, spentV0, targetSecV, segV0Sec, openPauseV0 })

      ctx.fixture('B3-S3-OBS-01 等待客户跨 2 服务小时用 SQL 夹具将 verifying 段 started_at 与 svc_pause(kind=verify).starts_at 同步前移至按本钟日历反推的 2 服务小时前（服务秒恰为 7200s），并分别推过期 warn_at/due_at 验证真实 Worker；退回由真实门户 feedback 接口完成')
      const verifyStartMs = snapshotSubtractServiceSeconds(calV, Date.now(), 7200)
      const verifyStartIso = new Date(verifyStartMs).toISOString()
      const todosV0 = slaAlertTodoCount(tVerifyObs.id)
      sql(`UPDATE svc_clock SET started_at='${verifyStartIso}', warn_at=now() - interval '2 minutes', due_at=now() + interval '2 hours' WHERE id='${cVerify0.id}';
           UPDATE svc_pause SET starts_at='${verifyStartIso}' WHERE clock_id='${cVerify0.id}' AND ends_at IS NULL;`)
      const dueVWin1Ms = new Date(sql(`SELECT due_at FROM svc_clock WHERE id='${cVerify0.id}'`)).getTime()
      await new Promise((r) => setTimeout(r, 4500))
      const cVerifyW1 = resolveClockFull(tVerifyObs.id)
      ctx.check('B3-S3-OBS-01 等待客户跨 2 服务小时且 warn_at 已过：spent_seconds 冻结不变、Worker 不写 breach_at 也不生成预警/超时待办、不改写 due_at',
        cVerifyW1.status === 'verifying' && Number(cVerifyW1.spent_seconds) === spentV0 && !cVerifyW1.breach_at && new Date(cVerifyW1.due_at).getTime() === dueVWin1Ms && slaAlertTodoCount(tVerifyObs.id) === todosV0,
        { spentBefore: spentV0, spentAfter: cVerifyW1.spent_seconds, breachAt: cVerifyW1.breach_at, todos: slaAlertTodoCount(tVerifyObs.id), todosBefore: todosV0 })

      const dueVPastSec = Math.floor((Date.now() - 90_000) / 1000) * 1000
      const dueVPastIso = new Date(dueVPastSec).toISOString()
      sql(`UPDATE svc_clock SET due_at='${dueVPastIso}' WHERE id='${cVerify0.id}'`)
      await new Promise((r) => setTimeout(r, 4500))
      const cVerifyW2 = resolveClockFull(tVerifyObs.id)
      ctx.check('B3-S3-OBS-01 等待客户跨 2 服务小时且 due_at 已过：Worker 多周期仍不写 breach_at、不改写冻结 due_at、不生成升级待办',
        cVerifyW2.status === 'verifying' && Number(cVerifyW2.spent_seconds) === spentV0 && !cVerifyW2.breach_at && new Date(cVerifyW2.due_at).getTime() === dueVPastSec && slaAlertTodoCount(tVerifyObs.id) === todosV0,
        { status: cVerifyW2.status, breachAt: cVerifyW2.breach_at, dueAtMs: new Date(cVerifyW2.due_at).getTime(), dueVPastSec, todos: slaAlertTodoCount(tVerifyObs.id) })

      await fillAny(page, 'sla-type-filter', 'resolve', '解决时限')
      await fillAny(page, 'sla-status-filter', 'verifying', '暂止待确认')
      await clickByTest(page, 'sla-apply-filter')
      await page.waitForLoadState('networkidle').catch(() => {})
      await page.waitForTimeout(800)
      const cardRunning = (await page.locator('[data-test="sla-stat-running"] .stat-num').innerText()).trim()
      const cardWarn = (await page.locator('[data-test="sla-stat-warn"] .stat-num').innerText()).trim()
      const cardBreach = (await page.locator('[data-test="sla-stat-breach"] .stat-num').innerText()).trim()
      const cardTotal = Number((await page.locator('[data-test="sla-stat-total"] .stat-num').innerText()).trim())
      ctx.check('B3-S3-OBS-01 UI-05-08 verifying 筛选下摘要卡片「计时中/80% 预警/超时」均为 0（verifying 不计入计时中/预警/超时摘要）',
        cardRunning === '0' && cardWarn === '0' && cardBreach === '0' && cardTotal >= 1,
        { cardRunning, cardWarn, cardBreach, cardTotal })

      const expDueVText = fmtExpectedBeijing(cVerifyW2.due_at)
      const rowV = page.locator('[data-test="sla-clock-table"] tbody tr').filter({ hasText: expDueVText }).filter({ has: page.locator('[data-test="sla-stage-verifying"]') }).first()
      const rowVCount = await rowV.count()
      const rowVText = rowVCount ? await rowV.innerText() : ''
      const dueNoteV = await page.locator(`[data-test="sla-due-note-${cVerify0.id}"]`).innerText().catch(() => '')
      ctx.check('B3-S3-OBS-01 UI-05-08 verifying 行 due_at 已过仍显示「解决钟暂止（待客户确认）」与停表冻结提示，不误报「已超过服务时限」',
        rowVCount >= 1 && rowVText.includes('解决钟暂止（待客户确认）') && dueNoteV.includes('停表冻结') && dueNoteV.includes('待客户确认不计时') && !rowVText.includes('已超过服务时限'),
        { rowVCount, dueNoteV, rowVText: rowVText.slice(0, 220) })
      await shot(page, '12b-ui-05-08-verifying-frozen-obs01')

      const fbVObs = await portalFeedback(F.ctx.custAdmin, tVerifyObs.id, false, 'OBS-01 客户验证问题未完全解决，退回继续处理')
      const cVerifyRet = resolveClockFull(tVerifyObs.id)
      ctx.check('B3-S3-OBS-01 等待客户跨 2 服务小时后退回：接口 200、工单恢复 working、解决钟 running 且 spent_seconds 保留退回前已耗（不吞前段也不累计等待时段）',
        fbVObs.status === 200 && dbTicket(tVerifyObs.id).status === 'working' && cVerifyRet.status === 'running' && Number(cVerifyRet.spent_seconds) === spentV0,
        { http: fbVObs.status, ticketStatus: dbTicket(tVerifyObs.id).status, clockStatus: cVerifyRet.status, spentBefore: spentV0, spentAfter: cVerifyRet.spent_seconds })
      const dueRetVMs = new Date(cVerifyRet.due_at).getTime()
      const segRetVSec = snapshotServiceSecondsBetween(calV, new Date(cVerifyRet.started_at).getTime(), dueRetVMs)
      ctx.check('B3-S3-OBS-01 客户退回后 due_at 无错位：从退回时刻按剩余服务时限精确顺延（剩余服务秒=目标-已耗）且不早于原冻结 due_at',
        segRetVSec === targetSecV - spentV0 && dueRetVMs >= dueV0Ms,
        { dueV0Ms, dueRetVMs, targetMinusSpent: targetSecV - spentV0, segRetVSec })
      const pauseClosedV = JSON.parse(sql(`SELECT jsonb_build_object('starts_at', starts_at, 'ends_at', ends_at, 'excluded_seconds', excluded_seconds) FROM svc_pause WHERE clock_id='${cVerify0.id}' AND kind='verify' ORDER BY starts_at DESC LIMIT 1`))
      const exSecV = Number(pauseClosedV.excluded_seconds)
      const calcPauseSpanV = snapshotServiceSecondsBetween(calV, new Date(pauseClosedV.starts_at).getTime(), new Date(pauseClosedV.ends_at).getTime())
      ctx.check('B3-S3-OBS-01 等待客户区段 svc_pause(kind=verify) 闭合且 excluded_seconds 无错位：ends_at 非空、等于区间真实服务秒且约为 2 个服务小时（7200s）',
        Boolean(pauseClosedV.ends_at) && Math.abs(exSecV - calcPauseSpanV) <= 1 && Math.abs(exSecV - 7200) <= 15,
        { excludedSeconds: exSecV, calcPauseSpanV, pauseClosedV })

      ctx.check('UI-05-08 无导出按钮', (await countExportButtons(page)).length === 0)
      await shot(page, '12-ui-05-08-sla-monitor')
    } finally {
      await context.close()
    }
    void tCal
  })

  await runScenario('S-STF-AUTO-CLOSE', '真实 Worker 自动关闭与例外：3 工作日到期关闭不冒充确认、幂等可重入、自动关闭重开 422 05_015 零副作用与新建引导、P1/manual_confirm 拦截', {
    uiCodes: ['UI-05-03', 'UI-05-08'],
    kind: '自动关闭/Worker',
  }, async (ctx) => {
    // 1. 正常 P3 自动关闭
    const tAuto = await driveToWorking(F, { title: `自动关闭样本-${F.runTag}`, categoryId: catBug.id, contractId: F.contracts.cStd.contractId, lineId: F.contracts.cStd.lineId, ownerCtx: F.ctx.svc, ownerEmpId: F.emp.svc, groupId: F.defs.g1.id, priorityUrgency: '普通' })
    await submitSolutionApi(F.ctx.svc, tAuto.id, '已修复报表缓存刷新问题并通过自动化回归')
    const solAuto = JSON.parse(sql(`SELECT jsonb_build_object('id', id, 'close_due', close_due, 'proposed_at', proposed_at) FROM svc_solution WHERE ticket_id='${tAuto.id}' ORDER BY round_no DESC LIMIT 1`))
    const sec3d = serviceSecondsBetween(new Date(solAuto.proposed_at).getTime(), new Date(solAuto.close_due).getTime(), 9, 18)
    ctx.check('P3 非人工确认工单提交方案后 close_due 自动设定为 3 工作日', sec3d === 3 * 9 * 3600 && dbTicket(tAuto.id).status === 'verify', { serviceDays: sec3d / (9 * 3600) })
    ctx.fixture('通过 SQL 将 close_due 前移至当前时刻前 1 分钟模拟 3 工作日到期（不改状态字段）；后续关闭完全由真实 hope-worker 执行')
    sql(`UPDATE svc_solution SET close_due = now() - interval '1 minute' WHERE id='${solAuto.id}'`)
    await waitForCondition(() => dbTicket(tAuto.id).status === 'closed', { timeoutMs: 20000, label: 'Worker 自动关闭 tAuto' })
    const solClosed = JSON.parse(sql(`SELECT jsonb_build_object('close_type', close_type, 'close_reason', close_reason, 'response', response, 'closed_at', closed_at) FROM svc_solution WHERE id='${solAuto.id}'`))
    ctx.check('自动关闭 close_type=automatic 且 response 为 NULL（绝不冒充客户确认）', solClosed.close_type === 'automatic' && solClosed.response === null && solClosed.closed_at !== null, solClosed)
    const trClosedBefore = Number(sql(`SELECT count(*) FROM svc_transition WHERE ticket_id='${tAuto.id}' AND new_status='closed'`))
    const rvClosed = dbTicket(tAuto.id).row_version
    await new Promise((r) => setTimeout(r, 5000))
    const trClosedAfter = Number(sql(`SELECT count(*) FROM svc_transition WHERE ticket_id='${tAuto.id}' AND new_status='closed'`))
    ctx.check('Worker 多周期重跑自动关闭幂等（迁移记录与 row_version 不重复增加）', trClosedAfter === 1 && trClosedBefore === 1 && dbTicket(tAuto.id).row_version === rvClosed, { trClosedBefore, trClosedAfter })

    // 门户 UI-05-03 核验自动关闭工单展示（状态已关闭、方案可见；S3-FIX-01：重开返回 422 05_015_NEW_TICKET_REQUIRED 且零副作用、页面如实提示）
    const snapReopenState = () => ({
      status: sql(`SELECT status FROM svc_ticket WHERE id='${tAuto.id}'`),
      rv: Number(sql(`SELECT row_version FROM svc_ticket WHERE id='${tAuto.id}'`)),
      clockHash: sql(`SELECT md5(COALESCE(string_agg(to_jsonb(c.*)::text, '|' ORDER BY c.id), '')) FROM svc_clock c WHERE c.ticket_id='${tAuto.id}'`),
      transHash: sql(`SELECT md5(COALESCE(string_agg(to_jsonb(tr.*)::text, '|' ORDER BY tr.id), '')) FROM svc_transition tr WHERE tr.ticket_id='${tAuto.id}'`),
      msgCount: Number(sql(`SELECT count(*) FROM svc_message WHERE ticket_id='${tAuto.id}'`)),
      solRespNull: sql(`SELECT response IS NULL FROM svc_solution WHERE id='${solAuto.id}'`),
    })
    const beforeReopenSnap = snapReopenState()
    const sameReopenSnap = (s) => s.status === beforeReopenSnap.status && s.rv === beforeReopenSnap.rv && s.clockHash === beforeReopenSnap.clockHash && s.transHash === beforeReopenSnap.transHash && s.msgCount === beforeReopenSnap.msgCount && s.solRespNull === 't'

    const pc = await realmLogin(F.browser, { realm: 'customer', login: F.members.custadmin.login, siteId: F.sites.siteA })
    const pp = await pc.newPage()
    const webBase = ENV.webBase
    try {
      await pp.goto(`${webBase}/portal/tickets/${tAuto.id}`, { waitUntil: 'networkidle' })
      await pp.locator('[data-test="portal-ticket-detail-page"]').waitFor({ state: 'visible', timeout: 10000 })
      const detailStatus = await pp.locator('[data-test="portal-detail-status"]').innerText()
      ctx.check('门户 UI-05-03 自动关闭工单显示已关闭状态与方案内容', /关闭/.test(detailStatus) && (await pp.locator('[data-test="portal-solution-text"]').count()) === 1, { detailStatus })

      const reopenRespPromise = pp.waitForResponse((r) => r.url().includes(`/api/portal/tickets/${tAuto.id}/reopen`) && r.request().method() === 'POST', { timeout: 15000 })
      await pp.locator('[data-test="portal-reopen-reason"]').fill('自动关闭后尝试申请原问题重开')
      await pp.locator('[data-test="portal-reopen-submit"]').click()
      const reopenBffResp = await reopenRespPromise
      await pp.locator('[data-test="portal-action-error"][data-error-code="05_015_NEW_TICKET_REQUIRED"]:visible').waitFor({ state: 'visible', timeout: 10000 })
      const reopenErrBox = pp.locator('[data-test="portal-action-error"]:visible')
      const reopenErrText = await reopenErrBox.innerText()
      const reopenErrDetail = await pp.locator('[data-test="portal-action-error-detail"]').innerText()
      const reopenErrCode = await reopenErrBox.getAttribute('data-error-code')
      const reopenErrKind = await reopenErrBox.getAttribute('data-error-kind')
      ctx.check('S3-FIX-01：门户 BFF 重开自动关闭工单返回 HTTP 422 且业务码 05_015_NEW_TICKET_REQUIRED（不再 500 INTERNAL）', reopenBffResp.status() === 422 && reopenErrCode === '05_015_NEW_TICKET_REQUIRED' && reopenErrKind === 'state', { http: reopenBffResp.status(), reopenErrCode, reopenErrKind })
      ctx.check('S3-FIX-01 页面如实提示：展示契约错误码与非客户确认/须新建原因，不误报「已超过 7 个自然日」标题、不显示成功横幅', reopenErrDetail.includes('与原结案轮次不符') && reopenErrDetail.includes('新建') && !reopenErrText.includes('已超过 7 个自然日重开期') && !(await pp.locator('[data-test="portal-action-success"]:visible').isVisible().catch(() => false)), { reopenErrText: reopenErrText.slice(0, 200) })
      const newInsteadBtn = pp.locator('[data-test="portal-new-instead"]:visible')
      const newInsteadHref = (await newInsteadBtn.getAttribute('href')) || ''
      ctx.check('S3-FIX-01 页面提供「新建关联工单」引导入口（引用原单号并指向 /portal/tickets/new）', (await newInsteadBtn.count()) === 1 && newInsteadHref.includes('/portal/tickets/new') && (await newInsteadBtn.innerText()).includes(dbTicket(tAuto.id).ticket_no), { newInsteadHref, text: await newInsteadBtn.innerText() })
      ctx.check('S3-FIX-01 页面重开被拒后状态、时钟、轨迹、留言与 response 零写入（DB 仍 closed、row_version 不变、时钟/轨迹哈希不变）', sameReopenSnap(snapReopenState()) && /关闭/.test(await pp.locator('[data-test="portal-detail-status"]').innerText()), { before: { rv: beforeReopenSnap.rv, status: beforeReopenSnap.status }, after: snapReopenState() })
      await pp.screenshot({ path: `${SHOT_DIR}/13-portal-auto-closed-422.png` })

      // 点击「新建关联工单」真实跳转 UI-05-02
      await newInsteadBtn.click()
      await pp.waitForURL((u) => u.pathname === '/portal/tickets/new', { timeout: 10000 })
      await pp.locator('[data-test="portal-new-ticket-page"]').waitFor({ state: 'visible', timeout: 10000 })
      ctx.check('点击「新建关联工单」跳转 UI-05-02 提交报障页且未改写原工单', new URL(pp.url()).pathname === '/portal/tickets/new' && sameReopenSnap(snapReopenState()), pp.url())

      // 直接打真实后端 API-05-015 复核契约 HTTP 状态码与错误码（不经 BFF）
      const directReopen = await api(F.ctx.custAdmin, 'POST', `/api/v1/portal/tickets/${tAuto.id}/reopen`, {
        body: { solution_id: solAuto.id, reason: '直接调用后端 API-05-015 复核自动关闭重开契约' },
        version: beforeReopenSnap.rv,
      })
      ctx.check('S3-FIX-01 直连后端 API-05-015 返回 HTTP 422 code=05_015_NEW_TICKET_REQUIRED 且状态/时钟/轨迹/版本零副作用', directReopen.status === 422 && directReopen.json?.code === '05_015_NEW_TICKET_REQUIRED' && sameReopenSnap(snapReopenState()), { http: directReopen.status, code: directReopen.json?.code, msg: directReopen.json?.message || directReopen.json?.msg })
    } finally {
      await pc.close()
    }

    // 2. P1 例外：close_due 初始为 NULL；即使人为强制推进 close_due，Worker 的 eligible_auto_close 仍按 P1 拦截
    const tP1 = await driveToWorking(F, { title: `P1不自动关闭样本-${F.runTag}`, categoryId: catBug.id, contractId: F.contracts.cStd.contractId, lineId: F.contracts.cStd.lineId, ownerCtx: F.ctx.svc, ownerEmpId: F.emp.svc, groupId: F.defs.g1.id, priorityUrgency: '紧急' })
    ctx.check('紧急工单初始优先级为 P1', dbTicket(tP1.id).priority === 'P1')
    const solP1 = await submitSolutionApi(F.ctx.svc, tP1.id, 'P1 故障应急恢复方案已上线，等待客户确认')
    const p1DueNull = sql(`SELECT close_due IS NULL FROM svc_solution WHERE id='${solP1.solution_id}'`)
    ctx.check('P1 工单提交解决方案后 close_due 保持 NULL（不进入自动关闭倒计时）', p1DueNull === 't')
    ctx.fixture('对 P1 样本强制 SQL 写入过去 close_due，专门验证 Worker eligible_auto_close 的第二层 P1 硬拦截')
    sql(`UPDATE svc_solution SET close_due = now() - interval '2 minutes' WHERE id='${solP1.solution_id}'`)
    await new Promise((r) => setTimeout(r, 6000))
    const p1SolAfter = sql(`SELECT COALESCE(close_type, 'null') FROM svc_solution WHERE id='${solP1.solution_id}'`)
    ctx.check('Worker 对 P1 工单即使 close_due 已过仍不自动关闭（保持 verify）', dbTicket(tP1.id).status === 'verify' && p1SolAfter === 'null', { status: dbTicket(tP1.id).status, closeType: p1SolAfter })
  })

  await runScenario('S-STF-UI09-ROSTER', 'UI-05-09 团队与排班：新建服务组、PATCH 修改、班次时间异常禁存与正常建班、值守覆盖、停用与恢复交接', {
    uiCodes: ['UI-05-09'],
    kind: '页面主流程/团队排班',
  }, async (ctx) => {
    const { context, page } = await uiLogin(F.browser, { login: 'svc01' })
    try {
      const webUi = ENV.uiBase
      await page.goto(`${webUi}/service/roster`, { waitUntil: 'networkidle' })
      await page.locator('[data-test="roster-group-table"]').waitFor({ state: 'visible' })
      ctx.check('UI-05-09 默认加载启用服务组列表与右侧面板', (await page.locator('[data-test="roster-group-table"] tbody tr').count()) >= 1 && (await page.locator('[data-test="roster-coverage"]').count()) >= 1)
      await page.locator('[data-test="roster-group-table"] tbody tr').filter({ hasText: F.defs.g1.code }).first().click()
      await page.waitForTimeout(600)
      const covText = await page.locator('[data-test="roster-coverage"]').innerText()
      const covNum = Number((covText.match(/当前时刻在班班次\s*(\d+)\s*个/) || [])[1])
      ctx.check('选择联调一组后当前值守覆盖统计正常显示（在班班次>0）且当前时间含北京标识', Number.isFinite(covNum) && covNum > 0 && covText.includes('（北京）'), covText.trim())

      // 新建服务组：空名称本地拦截
      await clickByTest(page, 'roster-open-create-group')
      const dlg = page.locator('[data-test="roster-create-group-dialog"]').first()
      await page.locator('[data-test="cg-code"]').waitFor({ state: 'visible' })
      await fillByTest(page, 'cg-name', '')
      const cg0 = page.__reqLog.writes.filter((w) => w.url.includes('/definitions/svc-group')).length
      await clickByTest(page, 'cg-submit')
      await page.waitForTimeout(400)
      const cg1 = page.__reqLog.writes.filter((w) => w.url.includes('/definitions/svc-group')).length
      ctx.check('服务组名称空本地拦截且零请求', cg1 === cg0)

      const newCode = `GX-${F.runTag}`.slice(0, 60)
      await fillByTest(page, 'cg-code', newCode)
      await fillByTest(page, 'cg-name', `UI新建联调服务组${F.runTag}`)
      await fillSmartSelectOrInput(page, 'cg-lead-select', 'cg-lead', F.emp.svc)
      await fillSmartSelectOrInput(page, 'cg-calendar-select', 'cg-calendar', F.calId)
      await clickByTest(page, 'cg-submit')
      await page.locator('[data-test="roster-create-group-dialog"]').waitFor({ state: 'hidden', timeout: 10000 })
      const gid = sql(`SELECT id FROM svc_group WHERE code='${escapeSql(newCode)}'`)
      ctx.check('新建服务组成功写入数据库且 active=true', Boolean(gid) && sql(`SELECT active FROM svc_group WHERE id='${gid}'`) === 't')

      // 刷新列表（切启停筛选再切回）找到新组并修改名称
      await page.goto(`${webUi}/service/roster`, { waitUntil: 'networkidle' })
      await page.locator('[data-test="roster-group-table"] tbody tr').filter({ hasText: newCode }).first().click()
      await page.waitForTimeout(600)
      const newName = `UI修改后服务组${F.runTag}`
      await fillByTest(page, 'group-name-input', newName)
      await fillSmartSelectOrInput(page, 'group-lead-select', 'group-lead-input', F.emp.svc)
      await clickByTest(page, 'group-patch-submit')
      await waitForCondition(() => sql(`SELECT name FROM svc_group WHERE id='${gid}'`) === newName, { label: 'PATCH 修改服务组名称生效' })
      ctx.check('PATCH 修改服务组名称成功落库', sql(`SELECT name FROM svc_group WHERE id='${gid}'`) === newName)

      // 排班本地时间异常禁存 + 正常建班
      await clickByTest(page, 'shift-fill-default')
      await fillByTest(page, 'shift-starts', '2026-12-26T18:00')
      await fillByTest(page, 'shift-ends', '2026-12-26T09:00')
      await fillSmartSelectOrInput(page, 'shift-employee-select', 'shift-employee-input', F.emp.wk2)
      await fillByTest(page, 'shift-capacity', '6')
      const sh0 = page.__reqLog.writes.filter((w) => w.url.includes('/definitions/svc-shift')).length
      await clickByTest(page, 'shift-submit-btn')
      await page.locator('[data-test="shift-local-errors"]').waitFor({ state: 'visible' })
      const sh1 = page.__reqLog.writes.filter((w) => w.url.includes('/definitions/svc-shift')).length
      ctx.check('班次结束早于开始本地拦截且零请求', sh1 === sh0, await page.locator('[data-test="shift-local-errors"]').innerText())

      const s1 = new Date(Date.now() + 60 * 60_000 + 8 * 3600_000).toISOString().slice(0, 16)
      const s2 = new Date(Date.now() + 8 * 3600_000 + 8 * 3600_000).toISOString().slice(0, 16)
      await fillByTest(page, 'shift-starts', s1)
      await fillByTest(page, 'shift-ends', s2)
      await fillSmartSelectOrInput(page, 'shift-employee-select', 'shift-employee-input', F.emp.wk2)
      await fillByTest(page, 'shift-skills', '远程诊断,数据库调优')
      await clickByTest(page, 'shift-submit-btn')
      await waitForCondition(() => Number(sql(`SELECT count(*) FROM svc_shift WHERE group_id='${gid}'`)) >= 1, { label: '新班次写入' })
      ctx.check('正常班次成功写入该服务组', Number(sql(`SELECT count(*) FROM svc_shift WHERE group_id='${gid}'`)) >= 1)

      // 停用 → 切换筛选到已停用 → 启用恢复
      await clickByTest(page, 'roster-disable-group')
      await page.locator('[data-test="group-toggle-confirm"]').waitFor({ state: 'visible' })
      await fillByTest(page, 'group-toggle-reason', '联调验证服务组停用交接检查')
      await clickByTest(page, 'group-toggle-confirm')
      await waitForCondition(() => sql(`SELECT active FROM svc_group WHERE id='${gid}'`) === 'f', { label: '服务组停用生效' })
      await page.locator('[data-test="roster-enable-group"]:visible').waitFor({ state: 'visible', timeout: 10000 })
      ctx.check('停用服务组（sm0501-1-a01）后 active=false 且面板即时切换为恢复按钮', sql(`SELECT active FROM svc_group WHERE id='${gid}'`) === 'f')

      await page.locator('[data-test="roster-active-filter"]').first().click()
      await page.locator('.el-select-dropdown:visible .el-select-dropdown__item').filter({ hasText: '已停用' }).first().click()
      await page.waitForTimeout(900)
      await page.locator('[data-test="roster-group-table"] tbody tr').filter({ hasText: newCode }).first().click()
      await page.waitForTimeout(600)
      await clickByTest(page, 'roster-enable-group')
      await page.locator('[data-test="group-toggle-confirm"]:visible').waitFor({ state: 'visible' })
      await fillByTest(page, 'group-toggle-reason', '排班与交接已完成，恢复服务组接单')
      await clickByTest(page, 'group-toggle-confirm')
      await waitForCondition(() => sql(`SELECT active FROM svc_group WHERE id='${gid}'`) === 't', { label: '服务组恢复启用' })
      ctx.check('恢复服务组（sm0501-1-a02）后 active=true', sql(`SELECT active FROM svc_group WHERE id='${gid}'`) === 't')
      ctx.check('UI-05-09 无导出按钮', (await countExportButtons(page)).length === 0)
      await shot(page, '14-ui-05-09-roster')
    } finally {
      await context.close()
    }
  })

  await runScenario('S-STF-UI10-TEMPLATES', 'UI-05-10 工单分类模板：预览确认拦截、字段必填校验、创建、停用保留旧工单、勾选确认后启用', {
    uiCodes: ['UI-05-10'],
    kind: '页面主流程/分类模板',
  }, async (ctx) => {
    const webUi = ENV.uiBase
    const { context, page } = await uiLogin(F.browser, { login: 'svc01' })
    try {
      await page.goto(`${webUi}/service/templates`, { waitUntil: 'networkidle' })
      await page.locator('[data-test="tpl-table"]').waitFor({ state: 'visible' })
      const compTag = await page.locator(`[data-test="tpl-active-tag-${catBug.code}"]`).count()
      ctx.check('分类列表展示已有分类与启停标签', compTag >= 1)

      const code = `CT-${F.runTag}`.slice(0, 60)
      await fillByTest(page, 'tpl-form-code', code)
      await fillByTest(page, 'tpl-form-name', `UI模板分类${F.runTag}`)
      await fillAny(page, 'tpl-form-group', F.defs.g1.id, F.defs.g1.name)
      await fillByTest(page, 'tpl-form-fields', '故障现象\n影响范围')
      await fillByTest(page, 'tpl-form-required', '不在字段列表的必填项')
      await setElCheckbox(page, 'tpl-preview-checkbox', false)
      const c0 = page.__reqLog.writes.filter((w) => w.url.includes('/definitions/svc-category')).length
      await clickByTest(page, 'tpl-create-submit')
      await page.locator('[data-test="tpl-form-errors"]').waitFor({ state: 'visible' })
      const eTxt = await page.locator('[data-test="tpl-form-errors"]').innerText()
      const c1 = page.__reqLog.writes.filter((w) => w.url.includes('/definitions/svc-category')).length
      ctx.check('模板必填项不在字段列表且未勾选预览确认被本地拦截、零请求', c1 === c0 && eTxt.includes('不在模板字段列表') && eTxt.includes('预览'), eTxt)

      await fillByTest(page, 'tpl-form-required', '故障现象')
      await setElCheckbox(page, 'tpl-preview-checkbox', true)
      await clickByTest(page, 'tpl-create-submit')
      await waitForCondition(() => Boolean(sql(`SELECT id FROM svc_category WHERE code='${escapeSql(code)}'`)), { label: '分类模板创建成功' })
      const cid = sql(`SELECT id FROM svc_category WHERE code='${escapeSql(code)}'`)
      ctx.check('勾选预览确认并修正字段后分类创建成功', Boolean(cid))

      // 停用并验证停用前创建的历史工单 category_id 引用不被抹除
      const oldTicket = await makeStaffTicket(F.ctx.svc, { customerId: custA.id, contactId: custA.contactId, categoryId: cid, title: `停用前历史工单-${F.runTag}` })
      ctx.check('停用前已用该分类创建历史工单且分类引用等于新分类', sql(`SELECT category_id FROM svc_ticket WHERE id='${oldTicket.id}'`) === cid)
      await page.goto(`${webUi}/service/templates`, { waitUntil: 'networkidle' })
      await page.locator(`[data-test="tpl-disable-${code}"]`).first().waitFor({ state: 'visible', timeout: 10000 })
      await page.locator(`[data-test="tpl-disable-${code}"]`).first().click()
      await page.locator('[data-test="tpl-toggle-dialog"]').waitFor({ state: 'visible' })
      await clickByTest(page, 'tpl-toggle-confirm')
      await page.locator('[data-test="tpl-toggle-dialog"]').waitFor({ state: 'hidden', timeout: 10000 })
      await waitForCondition(() => sql(`SELECT active FROM svc_category WHERE id='${cid}'`) === 'f', { label: '分类停用' })
      await page.waitForTimeout(600)
      const oldCat = sql(`SELECT category_id FROM svc_ticket WHERE id='${oldTicket.id}'`)
      const tagText = await page.locator(`[data-test="tpl-active-tag-${code}"]`).first().innerText().catch(() => '')
      ctx.check('分类停用后 active=false，页面标签显示停用，且停用前历史工单 category_id 原样保留', oldCat === cid && tagText.includes('停'), { oldCat, tagText })
      await shot(page, '15a-ui-05-10-disabled-keeps-history')

      // 打开启用弹窗，验证启用前须勾选预览确认
      await page.locator(`[data-test="tpl-enable-${code}"]:visible`).first().click()
      await page.locator('[data-test="tpl-toggle-dialog"]:visible').waitFor({ state: 'visible' })
      const en0 = page.__reqLog.writes.filter((w) => w.url.includes('sm0503-1-a02')).length
      await clickByTest(page, 'tpl-toggle-confirm')
      await page.locator('[data-test="tpl-toggle-errors"]').waitFor({ state: 'visible' })
      const en1 = page.__reqLog.writes.filter((w) => w.url.includes('sm0503-1-a02')).length
      ctx.check('启用前未勾选「已预览并确认客户填写项」被本地拦截且零请求', en1 === en0, await page.locator('[data-test="tpl-toggle-errors"]').innerText())

      await setElCheckbox(page, 'tpl-enable-preview-check', true)
      await clickByTest(page, 'tpl-toggle-confirm')
      await page.locator('[data-test="tpl-toggle-dialog"]').waitFor({ state: 'hidden', timeout: 10000 })
      await waitForCondition(() => sql(`SELECT active FROM svc_category WHERE id='${cid}'`) === 't', { label: '分类重新启用' })
      ctx.check('勾选确认后分类启用成功 active=true', sql(`SELECT active FROM svc_category WHERE id='${cid}'`) === 't')
      ctx.check('UI-05-10 无导出按钮', (await countExportButtons(page)).length === 0)
      await shot(page, '15-ui-05-10-templates')
    } finally {
      await context.close()
    }
  })
}
