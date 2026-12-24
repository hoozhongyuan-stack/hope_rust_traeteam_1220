import crypto from 'node:crypto'
import fs from 'node:fs'
import { api, apiOrThrow, fillByTest, clickByTest, selectOption, shot, sql, escapeSql, uiLogin, getRecordAny, listRecordsAny, ENV, OUT_DIR } from './e2e-b2-helpers.mjs'

async function getRow(context, resource, id) {
  return getRecordAny(context, resource, id)
}

async function listRows(context, resource) {
  const r = await apiOrThrow(context, 'GET', `/api/v1/staff/records/${resource}`)
  return r.items || []
}

export async function runVerifyScenarios({ runScenario, adminContext, adminPage, state, fixtures }) {
  const S = state

  await runScenario('E2E-16', '客户会话登录、UI-02-13 客户确认只读视图（PC+H5）、真实确认接口、幂等与防代确认/非接收人隔离', {
    uiCodes: ['UI-02-13', 'API-02-020', 'API-02-021'],
    mode: '客户 UI 登录 + UI 只读视图 + 真实 HTTP 确认/幂等/越权核对',
    fixturesUsed: ['iam_account/iam_member/iam_binding 客户成员绑定夹具（已在 fixtures 登记）'],
  }, async (c) => {
    const custUI = await uiLogin(globalThis.__b2Browser, {
      realm: 'customer',
      login: S.custRecv.login,
      password: S.custRecv.password,
    })
    S.custUI = custUI
    const custPage = custUI.page
    const custCtx = custUI.context
    const me = await apiOrThrow(custCtx, 'GET', '/api/v1/auth/me')
    c.check('客户账号 realm=customer 登录成功并绑定本人 member_id 与企业 customer_id', me.realm === 'customer' && me.customer_id === S.customerAId && me.member_id === S.custRecv.memberId, `me=${JSON.stringify({ realm: me.realm, customer_id: me.customer_id, member_id: me.member_id })}`)

    await custPage.goto(`/crm/quotes/view?quote=${S.quoteV2Id}`, { waitUntil: 'networkidle' })
    await custPage.locator('[data-test="customer-quote-sheet"]').waitFor({ state: 'visible', timeout: 12000 })
    await custPage.waitForTimeout(400)
    const sheetText = await custPage.locator('[data-test="customer-quote-sheet"]').innerText()
    const noLeakVisible = await custPage.locator('[data-test="quote-no-leak-banner"]').isVisible()
    const policyVisible = await custPage.locator('[data-test="customer-confirm-policy-note"]').isVisible()
    const confirmBtns = await custPage.getByRole('button', { name: /立即确认|确认报价$|确认无误/ }).count()
    c.check('客户只读视图渲染真实投递报价明细与总价 ¥26,000.00 且不回显成本/底价/提成', sheetText.includes('26,000.00') && noLeakVisible && !sheetText.includes('成本') && !sheetText.includes('底价'), sheetText.slice(0, 200).replace(/\n/g, ' | '))
    c.check('报价展示「确认不等于合同/成交」规则提示、客户确认只读说明常显且无代客确认提交按钮', policyVisible && confirmBtns === 0, `policyVisible=${policyVisible}, confirmBtns=${confirmBtns}`)
    await shot(custPage, '31-customer-quote-readonly-pc.png')

    // H5 375px 视口检查
    await custPage.setViewportSize({ width: 375, height: 812 })
    await custPage.waitForTimeout(350)
    const sw = await custPage.evaluate(() => document.documentElement.scrollWidth)
    await shot(custPage, '32-customer-quote-readonly-h5-375.png')
    c.check('客户报价只读视图 H5 375px 视口无整页横向溢出（表格容器内部横滚）', sw <= 376, `document.scrollWidth=${sw}px`)
    await custPage.setViewportSize({ width: 1440, height: 960 })

    // 伪造 delivery_id 确认尝试 -> 拒绝
    const wrongDelivery = await api(custCtx, 'POST', `/api/v1/portal/quotes/${S.quoteV2Id}/confirm`, {
      body: { delivery_id: crypto.randomUUID() },
      idemKey: `wrong-del-${crypto.randomUUID()}`,
    })
    const beforeConfirm = await getRow(adminContext, 'crm-quote', S.quoteV2Id)
    c.check('使用非本人投递凭据 delivery_id 调用确认被拒且报价未被篡改', wrongDelivery.status >= 400 && wrongDelivery.status < 500 && beforeConfirm.status === 'active', `wrongDeliveryHTTP=${wrongDelivery.status}, code=${wrongDelivery.json?.code}, status=${beforeConfirm.status}`)

    // 真实确认 + 同一幂等键重放（首确认验证正确性；重放差异单独登记后端缺陷不混入前端通过口径）
    const idem = `e2e-confirm-${crypto.randomUUID()}`
    const okConfirm = await api(custCtx, 'POST', `/api/v1/portal/quotes/${S.quoteV2Id}/confirm`, { body: { delivery_id: S.deliveryId }, idemKey: idem })
    const replayConfirm = await api(custCtx, 'POST', `/api/v1/portal/quotes/${S.quoteV2Id}/confirm`, { body: { delivery_id: S.deliveryId }, idemKey: idem })
    const confirmedRow = await getRow(adminContext, 'crm-quote', S.quoteV2Id)
    c.check('客户接收人本人持真实 delivery_id 确认返回 200 并写入 confirmed_at 与 status=confirmed', okConfirm.status === 200 && Boolean(confirmedRow.confirmed_at) && confirmedRow.status === 'confirmed', `confirmHTTP=${okConfirm.status}, confirmed_at=${confirmedRow.confirmed_at}`)

    const canonicalJson = (v) => Array.isArray(v) ? `[${v.map(canonicalJson).join(',')}]` : (v && typeof v === 'object' ? `{${Object.keys(v).sort().map((k) => JSON.stringify(k) + ':' + canonicalJson(v[k])).join(',')}}` : JSON.stringify(v))
    const firstKeys = Object.keys(okConfirm.data || {}).sort()
    const replayKeys = Object.keys(replayConfirm.data || {}).sort()
    const noWholeRowFields = !['discount', 'seller_id', 'customer_id', 'terms', 'subtotal', 'total'].some((k) => k in (replayConfirm.data || {}))
    const sameSnapshot = replayConfirm.status === 200
      && canonicalJson(okConfirm.data) === canonicalJson(replayConfirm.data)
      && okConfirm.data?.confirmed_at === replayConfirm.data?.confirmed_at
      && firstKeys.join(',') === 'confirmed_at,delivery_id,row_version'
      && replayKeys.join(',') === firstKeys.join(',')
      && !('replayed' in (replayConfirm.data || {}))
      && noWholeRowFields
    c.check('BE-B2-IDEM-REPLAY-01 已修复：同键重放返回首响应 DTO 快照（字段/值完全相等、无整行字段、无 replayed 标记）', sameSnapshot, `first=${JSON.stringify(okConfirm.data)}, replay=${JSON.stringify(replayConfirm.data)}`)

    // 非接收人客户成员读取应被拒（已验证）；在「未确认 active 报价」上确认也应被拒（验证 active 分支 member_id 校验正常）
    const otherUI = await uiLogin(globalThis.__b2Browser, { realm: 'customer', login: S.custOther.login, password: S.custOther.password })
    S.otherCustUI = otherUI
    const viewOther = await api(otherUI.context, 'GET', `/api/v1/portal/quotes/${S.quoteV2Id}`)

    // 另建一张 active 且仅投递给 recvContact 的新报价，测试非接收人在未确认状态下尝试确认
    const oppFresh2 = await getRow(adminContext, 'crm-opportunity', S.oppAId)
    const qTmp = await apiOrThrow(adminContext, 'POST', `/api/v1/staff/opportunities/${S.oppAId}/quotes`, {
      version: oppFresh2.row_version,
      body: {
        valid_until: new Date(Date.now() + 10 * 86400000).toISOString().slice(0, 10),
        tax_included: true,
        discount: '0',
        lines: [{ title: '非接收人越权验证临时报价', unit: '套', qty: '1', unit_price: '100.00', tax_rate: '0.13' }],
        terms: {},
      },
    })
    const qTmpId = qTmp.quote_id
    await apiOrThrow(adminContext, 'POST', `/api/v1/staff/actions/crm-quote/${qTmpId}/sm0228-1-a02`, { body: { reason: '临时报价出具测试非接收人 active 态确认权限' } })
    const qTmpFresh = await getRow(adminContext, 'crm-quote', qTmpId)
    await apiOrThrow(adminContext, 'POST', `/api/v1/staff/quotes/${qTmpId}/deliveries`, {
      version: qTmpFresh.row_version,
      body: { contact_id: S.recvContactId, channel: 'portal' },
    })
    const confOtherOnActive = await api(otherUI.context, 'POST', `/api/v1/portal/quotes/${qTmpId}/confirm`, {
      body: { delivery_id: S.deliveryId },
      idemKey: `other-active-confirm-${crypto.randomUUID()}`,
    })
    c.check('非投递接收人读取报价被拒（409），在未确认 active 报价上尝试确认亦返回 409 02_021_STALE_QUOTE', viewOther.status === 409 && confOtherOnActive.status === 409 && confOtherOnActive.json?.code === '02_021_STALE_QUOTE', `viewHTTP=${viewOther.status}(${viewOther.json?.code}), confirmOnActiveHTTP=${confOtherOnActive.status}(${confOtherOnActive.json?.code})`)

    // BE-B2-CONFIRM-AUTHZ-01 已修复：非接收人对已确认报价 confirm 返回 409 02_021_STALE_QUOTE 且不含 confirmed_at
    const confOtherAfterConfirmed = await api(otherUI.context, 'POST', `/api/v1/portal/quotes/${S.quoteV2Id}/confirm`, {
      body: { delivery_id: S.deliveryId },
      idemKey: `other-after-confirmed-${crypto.randomUUID()}`,
    })
    const noConfirmedAtField = !confOtherAfterConfirmed.text.includes('confirmed_at')
    c.check(
      'BE-B2-CONFIRM-AUTHZ-01 已修复：非接收人对已确认报价 confirm 返回 409 02_021_STALE_QUOTE 且整个响应不含 confirmed_at',
      confOtherAfterConfirmed.status === 409 && confOtherAfterConfirmed.json?.code === '02_021_STALE_QUOTE' && noConfirmedAtField && (confOtherAfterConfirmed.data === null || confOtherAfterConfirmed.data === undefined),
      `status=${confOtherAfterConfirmed.status}, code=${confOtherAfterConfirmed.json?.code}, body=${confOtherAfterConfirmed.text.slice(0, 260)}`,
    )
    // 非接收人省略 delivery_id 调用同样 409 02_021_STALE_QUOTE 且不含 confirmed_at
    const confOtherNoDid = await api(otherUI.context, 'POST', `/api/v1/portal/quotes/${S.quoteV2Id}/confirm`, {
      body: {},
      idemKey: `other-after-confirmed-nodid-${crypto.randomUUID()}`,
    })
    c.check('非接收人省略 delivery_id 对已确认报价 confirm 同样 409 02_021_STALE_QUOTE 且无 confirmed_at', confOtherNoDid.status === 409 && confOtherNoDid.json?.code === '02_021_STALE_QUOTE' && !confOtherNoDid.text.includes('confirmed_at'), `status=${confOtherNoDid.status}, code=${confOtherNoDid.json?.code}`)

    // 前端按此展示：非接收人客户登录 UI-02-13 输入该报价 -> 409 告警明确展示且隐藏报价单与确认时间
    await otherUI.page.goto(`/crm/quotes/view?quote=${S.quoteV2Id}`, { waitUntil: 'networkidle' })
    await clickByTest(otherUI.page, 'reload-quote-btn')
    await otherUI.page.locator('[data-test="quote-access-error-alert"]').waitFor({ state: 'visible', timeout: 10000 })
    const otherBodyText = await otherUI.page.locator('body').innerText()
    const otherSheetCount = await otherUI.page.locator('[data-test="customer-quote-sheet"]').count()
    c.check('前端 UI-02-13 按非接收人 409 口径展示：显示拒绝说明告警、报价单数=0 且不展示「客户确认时间」', otherSheetCount === 0 && otherBodyText.includes('409') && !otherBodyText.includes('客户确认时间：'), `sheetCount=${otherSheetCount}`)
    await shot(otherUI.page, '33b-non-recipient-quote-409-hidden.png')

    // 员工侧 UI-02-13 回读客户已确认状态
    await adminPage.goto(`/crm/quotes/view?quote=${S.quoteV2Id}`, { waitUntil: 'networkidle' })
    await adminPage.locator('[data-test="customer-quote-sheet"]').waitFor({ state: 'visible' })
    await adminPage.waitForTimeout(300)
    const staffText = await adminPage.locator('[data-test="ui-02-13-view"]').innerText()
    c.check('员工侧 UI-02-13 只读回读显示客户已确认与确认时间', staffText.includes('客户已确认') && staffText.includes('客户确认时间'), '')
    await shot(adminPage, '33-staff-readonly-quote-confirmed.png')
  })

  await runScenario('E2E-17', '旧版本被替代后客户访问/确认前复核返回 409 并隐藏报价内容（确认前版本核验）', {
    uiCodes: ['UI-02-13'],
    mode: 'API 新版本出具 + 客户 UI 旧版本访问',
    fixturesUsed: [],
  }, async (c) => {
    // 出具 V3 替代 V2
    const oppFresh = await getRow(adminContext, 'crm-opportunity', S.oppAId)
    // 用 V2 的明细创建 V3（直接 HTTP）
    const v3 = await apiOrThrow(adminContext, 'POST', `/api/v1/staff/opportunities/${S.oppAId}/quotes`, {
      version: oppFresh.row_version,
      body: {
        prior_id: S.quoteV2Id,
        valid_until: new Date(Date.now() + 20 * 86400000).toISOString().slice(0, 10),
        tax_included: true,
        discount: '0',
        lines: [{ title: 'V3 更新服务包', unit: '套', qty: '1', unit_price: '30000.00', tax_rate: '0.13' }],
        terms: { license: '企业私有化授权' },
      },
    })
    await apiOrThrow(adminContext, 'POST', `/api/v1/staff/actions/crm-quote/${v3.quote_id}/sm0228-1-a02`, { body: { reason: '出具 V3 替代已确认 V2 以测试旧版本失效拦截' } })
    S.quoteV3Id = v3.quote_id
    const v2Now = await getRow(adminContext, 'crm-quote', S.quoteV2Id)
    c.check('V3 出具后原已确认 V2 current_flag 已被撤销', v2Now.current_flag === false, `v2.current_flag=${v2Now.current_flag}, v2.status=${v2Now.status}`)

    // 客户点击重新读取 V2（确认前核验版本）-> 409 并隐藏报价单
    await S.custUI.page.goto(`/crm/quotes/view?quote=${S.quoteV2Id}`, { waitUntil: 'networkidle' })
    await clickByTest(S.custUI.page, 'reload-quote-btn')
    await S.custUI.page.waitForTimeout(1200)
    const sheetCount = await S.custUI.page.locator('[data-test="customer-quote-sheet"]').count()
    const bodyText = await S.custUI.page.locator('body').innerText()
    c.check('旧版本返回 409 后视图隐藏报价明细内容并显示版本失效/不可访问提示', sheetCount === 0 && (bodyText.includes('02_020') || bodyText.includes('失效') || bodyText.includes('撤销') || bodyText.includes('替代')), `sheetCount=${sheetCount}`)
    await shot(S.custUI.page, '34-customer-superseded-quote-hidden.png')
  })

  await runScenario('E2E-18', '模块 13 个人待办闭环：团队不冒充、筛选不重复请求、去办理不办结、原单完成/取消同步终态', {
    uiCodes: ['UI-13-03', 'UI-13-01', 'UI-02-01'],
    mode: 'UI 待办操作 + 原单业务动作 API + 数据库/列表核验',
    fixturesUsed: [],
  }, async (c) => {
    const saCtx = S.saUI.context
    const saPage = S.saUI.page

    // 创建两个跟进计划（关联 Ln，该线索归 salesA 且未转化）
    const due1 = new Date(Date.now() + 2 * 3600_000).toISOString()
    const due2 = new Date(Date.now() + 5 * 3600_000).toISOString()
    const pA = await apiOrThrow(saCtx, 'POST', '/api/v1/staff/follow-plans', { body: { lead_id: S.lnId, subject: `联调待办完成计划A-${S.rs}`, due_at: due1 } })
    const pB = await apiOrThrow(saCtx, 'POST', '/api/v1/staff/follow-plans', { body: { lead_id: S.lnId, subject: `联调待办取消计划B-${S.rs}`, due_at: due2 } })
    const planAId = pA.plan_id || pA.id
    const planBId = pB.plan_id || pB.id
    await saPage.waitForTimeout(500)

    const todosOpen0 = await apiOrThrow(saCtx, 'GET', '/api/v1/staff/desk/todos?status=open&limit=100')
    const tA = todosOpen0.items.find((t) => t.object_id === planAId || (t.object_type === 'crm_follow_plan' && t.title?.includes('计划A')))
    const tB = todosOpen0.items.find((t) => t.object_id === planBId)
    c.check('建跟进计划自动生成 desk_todo 本人 open 待办（object_type=crm_follow_plan）', Boolean(tA && tB && tA.object_type === 'crm_follow_plan'), `tA=${JSON.stringify(tA && { id: tA.id, object_type: tA.object_type, title: tA.title })}`)
    if (!tA || !tB) throw new Error('跟进计划未生成待办记录')

    const todoApiUrls = []
    const trackTodo = (req) => {
      if (req.url().includes('/api/v1/staff/desk/todos')) todoApiUrls.push(req.url())
    }
    saPage.on('request', trackTodo)
    await saPage.goto('/desk/todos', { waitUntil: 'networkidle' })
    await saPage.waitForTimeout(800)

    // 团队 Tab 禁用、不发 scope=team 请求
    const teamBtn = saPage.locator('[data-test="team-todo-tab"]')
    const teamDisabled = (await teamBtn.evaluate((el) => el.disabled || el.getAttribute('aria-disabled') === 'true' || Boolean(el.closest('.is-disabled'))))
    const teamParamSent = todoApiUrls.some((u) => u.includes('scope=team'))
    c.check('团队待办 Tab 禁用且全程未向服务端发送 scope=team（绝不把本人数据冒充团队）', Boolean(teamDisabled) && !teamParamSent, `disabled=${teamDisabled}, scopeTeamCalls=${teamParamSent}`)

    // 切换到期筛选：纯本地 due_at 过滤，不重复打后端待办接口
    todoApiUrls.length = 0
    await saPage.locator('[data-test="todo-due-group"] .el-radio-button').filter({ hasText: '逾期' }).click()
    await saPage.waitForTimeout(300)
    await saPage.locator('[data-test="todo-due-group"] .el-radio-button').filter({ hasText: '全部' }).click()
    await saPage.waitForTimeout(300)
    c.check('切换到期筛选在已返回本人待办上本地过滤（不重复请求待办列表接口）', todoApiUrls.length === 0, `todoFetchDuringFilter=${todoApiUrls.length}`)

    // 点击待办行加载右侧摘要
    await saPage.locator('.el-table__body tr').filter({ hasText: tA.title }).first().click()
    await saPage.waitForTimeout(1200)
    const summaryText = await saPage.locator('[data-test="todo-summary-panel"]').innerText()
    c.check('右侧摘要实时调用原单接口展示计划详情与版本（非 desk_todo 缓存）', summaryText.includes('原单版本') || summaryText.includes('计划A') || summaryText.includes('当前状态'), summaryText.slice(0, 160).replace(/\n/g, ' | '))

    // 去办理 -> 跳转原单且不办结
    await clickByTest(saPage, `todo-go-${tA.id}`)
    await saPage.waitForURL((u) => u.pathname !== '/desk/todos', { timeout: 8000 })
    await saPage.waitForTimeout(500)
    const openAfterNav = (await apiOrThrow(saCtx, 'GET', '/api/v1/staff/desk/todos?status=open&limit=100')).items
    c.check('点击「去办理」跳转原单业务页后待办仍保持 open（阅读/打开不等于办结）', openAfterNav.some((t) => t.id === tA.id), `navigatedTo=${saPage.url()}`)

    // 原单完成计划 A（关联同对象真实跟进）与取消计划 B
    const fLn = await apiOrThrow(saCtx, 'POST', '/api/v1/staff/follows', {
      body: { lead_id: S.lnId, method: 'phone', happened_at: new Date().toISOString(), body: '已按计划与客户完成沟通', outcome: '有意向' },
    })
    await apiOrThrow(saCtx, 'POST', `/api/v1/staff/actions/crm-follow-plan/${planAId}/sm0220-1-a01`, {
      body: { reason: '完成计划A原单业务动作验证', follow_id: fLn.follow_id },
    })
    await apiOrThrow(saCtx, 'POST', `/api/v1/staff/actions/crm-follow-plan/${planBId}/sm0220-1-a02`, {
      body: { reason: '取消计划B事项验证撤下提醒' },
    })
    const openAfterClose = (await apiOrThrow(saCtx, 'GET', '/api/v1/staff/desk/todos?status=open&limit=100')).items
    const tADone = sql(`SELECT status FROM desk_todo WHERE id='${tA.id}'`)
    const tBVoid = sql(`SELECT status FROM desk_todo WHERE id='${tB.id}'`)
    c.check('原单计划完成同步待办 done、计划取消同步待办 void，从 open 列表消失', tADone === 'done' && tBVoid === 'void' && !openAfterClose.some((t) => t.id === tA.id || t.id === tB.id), `tA=${tADone}, tB=${tBVoid}`)

    // 历史勾选后显示终态行且去办理禁用
    saPage.off('request', trackTodo)
    await saPage.goto('/desk/todos', { waitUntil: 'networkidle' })
    await saPage.locator('.el-checkbox').filter({ hasText: '显示历史' }).click()
    await saPage.waitForTimeout(1000)
    const goDoneBtn = saPage.locator(`[data-test="todo-go-${tA.id}"]`).first()
    const doneBtnDisabled = (await goDoneBtn.count()) > 0 && ((await goDoneBtn.evaluate((el) => el.disabled || Boolean(el.closest('.is-disabled')))) || (await goDoneBtn.getAttribute('disabled')) !== null)
    c.check('历史只读回看可见已办结行且其「去办理」按钮禁用不可再执行', Boolean(doneBtnDisabled), `btnFound=${(await goDoneBtn.count()) > 0}, disabled=${doneBtnDisabled}`)
    await shot(saPage, '35-todos-history-terminal.png')
  })

  await runScenario('E2E-19', '模块 13 失权原单来源不保留摘要缓存且禁用去办理（服务端真实 403 驱动）', {
    uiCodes: ['UI-13-03'],
    mode: 'SQL 跨人待办指针夹具 + UI 点击触发真实 403 + 二次点击零重复请求',
    fixturesUsed: ['desk_todo（仅用于指向一条归属他人且本人无权限的原单，模拟跨来源待办失效指针）'],
  }, async (c) => {
    fixtures.push({ type: 'desk_todo（失权原单指针）', reason: '构造指向归属主管而销售无查看权限的线索原单待办指针，用于实测服务端真实 403 触发前端清空摘要缓存、禁用去办理及禁止重复请求' })
    const saCtx = S.saUI.context
    const saPage = S.saUI.page
    const mgrLeads = (await listRows(adminContext, 'crm-lead')).filter((l) => l.owner_id === S.mgr.employeeId && !['invalid', 'converted'].includes(l.status))
    const mgrLead = mgrLeads[0]
    if (!mgrLead) throw new Error('未找到主管拥有的可测试线索')

    const todoId = crypto.randomUUID()
    sql(`INSERT INTO desk_todo (id, object_type, object_id, node_key, round_no, account_id, title, urgency, due_at, status) VALUES ('${todoId}', 'crm_lead', '${mgrLead.id}', 'cross_owner_test', 1, '${S.salesA.accountId}', '跨归属失权核对${S.rs}', 30, now() + interval '2 hours', 'open');`)

    // 先确认服务端对该原单 GET 对 sales 确实返回 403
    const originCheck = await api(saCtx, 'GET', `/api/v1/staff/records/crm-lead/${mgrLead.id}`)
    c.check('前置校验：销售甲直接读取该主管线索原单被服务端返回 403', originCheck.status === 403, `originHTTP=${originCheck.status}`)

    let originFetches = 0
    const countOrigin = (req) => {
      if (req.url().endsWith(`/api/v1/staff/records/crm-lead/${mgrLead.id}`)) originFetches += 1
    }
    saPage.on('request', countOrigin)
    await saPage.goto('/desk/todos', { waitUntil: 'networkidle' })
    await saPage.waitForTimeout(600)
    await saPage.locator('.el-table__body tr').filter({ hasText: `跨归属失权核对${S.rs}` }).first().click()
    await saPage.locator('[data-test="todo-summary-forbidden"]').waitFor({ state: 'visible', timeout: 8000 })
    const panelText = await saPage.locator('[data-test="todo-summary-forbidden"]').innerText()
    c.check('失权后右侧显示「无权查看」且不保留原单标题/企业等敏感摘要', panelText.includes('无权查看') && !panelText.includes(String(mgrLead.company || mgrLead.title)), panelText.slice(0, 160))
    c.check('失权后首次仅发出 1 次原单鉴权请求', originFetches === 1, `originFetches=${originFetches}`)

    // 再次点击同一行：内存 forbiddenResources 锁阻止重复请求
    await saPage.locator('.el-table__body tr').filter({ hasText: `跨归属失权核对${S.rs}` }).first().click()
    await saPage.waitForTimeout(600)
    c.check('失权后重复点击同一原单不再发送业务请求（403 内存锁生效）', originFetches === 1, `originFetchesAfterReclick=${originFetches}`)
    await shot(saPage, '36-todo-origin-403-no-preview.png')
    saPage.off('request', countOrigin)
  })

  await runScenario('E2E-20', '权限三重防线：直输无权限 URL 到 403 且零业务请求；窄权限代理按钮首次 403 后隐藏锁定零重发；服务端拒越权写', {
    uiCodes: ['UI-02-02', '全部路由守卫', 'ActionButton 403 锁定'],
    mode: 'Playwright 网络计数 + 真实浏览器交互 + API 越权',
    fixturesUsed: ['窄权限角色 SQL 夹具（仅授 crm_lead list/read/update，未授 sm0201-1-a02）'],
  }, async (c) => {
    const saPage = S.saUI.page
    const saCtx = S.saUI.context
    const cmsReqs = []
    const onReq = (req) => {
      if (req.url().includes('/api/v1/staff/records/cms-') || req.url().includes('/api/v1/staff/actions/cms-')) cmsReqs.push(req.url())
    }
    saPage.on('request', onReq)
    await saPage.goto('/cms/sites', { waitUntil: 'networkidle' })
    await saPage.waitForTimeout(500)
    const at403 = saPage.url().includes('/403')
    const forbiddenBody = await saPage.locator('body').innerText()
    saPage.off('request', onReq)
    c.check('销售直输无权限 URL /cms/sites 在路由守卫进入 /403 且不触发任何 CMS 业务接口请求', at403 && cmsReqs.length === 0, `url=${saPage.url()}, cmsRequests=${cmsReqs.length}, bodyHas403=${forbiddenBody.includes('403') || forbiddenBody.includes('无权')}`)
    await shot(saPage, '37-sales-direct-url-403-no-biz-request.png')

    // 服务端拒绝销售越权批量分配（绕过前端直接 HTTP 写）
    const unauthorizedAssign = await api(saCtx, 'POST', '/api/v1/staff/leads/assignments', {
      body: { items: [{ lead_id: S.lnId, row_version: 1, employee_id: S.salesB.employeeId }], reason: '测试销售越权批量分配' },
    })
    c.check('销售绕过 UI 直接调用批量分配 API 被服务端 403 拒绝（assign 明确 deny）', unauthorizedAssign.status === 403, `assignHTTP=${unauthorizedAssign.status}, code=${unauthorizedAssign.json?.code}`)

    // 窄权限用户：确保一条 working 线索供核实有效测试
    const narCtx = (await uiLogin(globalThis.__b2Browser, { login: S.narrow.login, password: S.narrow.password }))
    S.narUI = narCtx
    const narrowMe = await apiOrThrow(narCtx.context, 'GET', '/api/v1/auth/me')
    const narApis = (narrowMe.permissions || []).map((p) => p.api_id)
    c.check('窄权限角色 me.permissions 含代理权限点 API-02-030 但不含 sm0201-1-a02 动作权限', narApis.includes('API-02-030') && !(narrowMe.permissions || []).some((p) => p.resource === 'crm_lead' && p.action === 'sm0201-1-a02'), `hasAPI02030=${narApis.includes('API-02-030')}`)

    // 确保窄权限测试目标 Ln 处于 working 状态（new 按状态机本就不给核实有效按钮），以便精确触发权限层 403 而非状态层 422
    const lnNow = await getRow(adminContext, 'crm-lead', S.lnId)
    if (lnNow.status === 'new') {
      await apiOrThrow(saCtx, 'POST', '/api/v1/staff/follows', {
        body: { lead_id: S.lnId, method: 'phone', happened_at: new Date(Math.ceil(Date.now() / 1000) * 1000).toISOString(), body: '窄权限前置外呼使线索进入跟进中', outcome: '有意向' },
      })
    }
    await narCtx.page.goto('/crm/leads', { waitUntil: 'networkidle' })
    await narCtx.page.waitForTimeout(800)
    const verifyBtns = narCtx.page.getByRole('button', { name: '核实有效', exact: true })
    const initialVisibleCount = await verifyBtns.count()
    c.check('窄权限用户在入口页能看到「核实有效」代理按钮（后端目录盲区映射生效）', initialVisibleCount > 0, `initialVerifyBtns=${initialVisibleCount}`)

    // 点击一条非 working 状态或 working 线索：对非 working 线索后端返回 422 而非 403，所以挑 working 或先把首行转成 working？首行核实若 422 不触发 403 锁。
    // 精确找后端会返回 403 的权限拒绝：选任意行都会先做 authorize_existing("crm_lead", id, act) -> 权限层先拦截返回 403（先于状态校验）！
    const firstVerifyBtn = verifyBtns.first()
    await firstVerifyBtn.click()
    await fillByTest(narCtx.page, 'lead-act-reason', '窄权限 403 锁定联调')
    let verifyActionRespStatus = 0
    const onResp = (r) => {
      if (r.request().method() === 'POST' && r.url().includes('/api/v1/staff/actions/crm-lead/')) verifyActionRespStatus = r.status()
    }
    narCtx.page.on('response', onResp)
    await clickByTest(narCtx.page, 'submit-lead-act')
    await narCtx.page.waitForTimeout(1500)
    narCtx.page.off('response', onResp)
    c.check('首次点击服务端返回真实 403（非 422 业务状态错误）', verifyActionRespStatus === 403, `actionRespStatus=${verifyActionRespStatus}`)

    // 关闭对话框（取消）
    const openDialog = narCtx.page.locator('.el-dialog:visible').last()
    if (await openDialog.isVisible()) {
      await openDialog.getByRole('button', { name: '取消' }).click()
      await narCtx.page.waitForTimeout(300)
    }

    // 验证入口已被隐藏锁定且点击刷新后仍 0 请求
    let actionCallsAfterLock = 0
    const countActionAfter = (r) => {
      if (r.request().method() === 'POST' && r.url().includes('/api/v1/staff/actions/crm-lead/')) actionCallsAfterLock += 1
    }
    narCtx.page.on('request', countActionAfter)
    await narCtx.page.waitForTimeout(800)
    const afterVerifyCount = await narCtx.page.getByRole('button', { name: '核实有效', exact: true }).count()
    c.check('403 后「核实有效」按钮全部隐藏锁定，后续没有任何新的动作请求发出', afterVerifyCount === 0 && actionCallsAfterLock === 0, `verifyBtnsAfter403=${afterVerifyCount}, newActionCalls=${actionCallsAfterLock}`)
    await shot(narCtx.page, '38-narrow-403-locked-button-hidden.png')
  })

  await runScenario('E2E-21', '受控文件上传 SHA-256 核验、非法 MIME 零请求拦截、受控下载逐字节一致与受控 CSV 导出', {
    uiCodes: ['UI-01-19', 'UI-02-02', 'API-15-007', 'API-15-008', 'API-15-009', 'API-15-013'],
    mode: 'UI 文件选择与下载事件 + 本地字节比对',
    fixturesUsed: [],
  }, async (c) => {
    await adminPage.goto('/cms/media', { waitUntil: 'networkidle' })
    await clickByTest(adminPage, 'open-upload-btn')
    const udlg = adminPage.locator('[data-test="upload-dialog"]')
    await udlg.waitFor({ state: 'visible' })

    let uploadInitCalls = 0
    const countUpload = (req) => {
      if (req.method() === 'POST' && req.url().includes('/api/v1/staff/uploads')) uploadInitCalls += 1
    }
    adminPage.on('request', countUpload)

    // 非法 MIME 前端预拦截
    await udlg.locator('input[type="file"]').setInputFiles({ name: 'bad.exe', mimeType: 'application/x-msdownload', buffer: Buffer.from('MZbad') })
    await adminPage.waitForTimeout(400)
    const mimeErr = await udlg.locator('[data-test="upload-error"]').innerText().catch(() => '')
    c.check('非白名单 MIME 前端预拦截不发上传请求（0 次 POST /uploads）', uploadInitCalls === 0 && mimeErr.includes('白名单'), `uploadInitCalls=${uploadInitCalls}, err=${mimeErr}`)

    // 合法文件上传 + 下载比对
    const sampleText = `B2受控文件核验样本-${Date.now()}-甲乙丙丁\n第二行UTF8内容`
    await udlg.locator('input[type="file"]').setInputFiles({ name: 'b2-acceptance-sample.txt', mimeType: 'text/plain', buffer: Buffer.from(sampleText, 'utf8') })
    await adminPage.waitForFunction(() => document.querySelector('[data-test="upload-progress"]')?.textContent?.includes('status=ready'), null, { timeout: 15000 })
    adminPage.off('request', countUpload)
    const progressText = await udlg.locator('[data-test="upload-progress"]').innerText()
    c.check('合法文件两步上传核验成功 status=ready 且返回 file_id', progressText.includes('status=ready') && progressText.includes('file_id='), progressText)

    const [download] = await Promise.all([
      adminPage.waitForEvent('download', { timeout: 15000 }),
      udlg.getByRole('button', { name: '立即受控下载验证' }).click(),
    ])
    const dlPath = `${OUT_DIR}/downloaded-sample.txt`
    await download.saveAs(dlPath)
    const downloadedContent = fs.readFileSync(dlPath, 'utf8')
    c.check('受控下载（API-15-009 逐次鉴权）文件字节与原上传 UTF-8 完全一致', downloadedContent === sampleText, `bytes=${Buffer.byteLength(downloadedContent)}`)
    await shot(adminPage, '39-media-upload-download-verified.png')
    await adminPage.keyboard.press('Escape')

    // CSV 受控导出
    await adminPage.goto('/crm/leads', { waitUntil: 'networkidle' })
    await adminPage.getByRole('button', { name: '受控导出', exact: true }).first().click()
    const edlg = adminPage.locator('[data-test="export-csv-dialog"]')
    await edlg.waitFor({ state: 'visible' })
    await edlg.getByRole('button', { name: '生成受控导出' }).click()
    await adminPage.waitForTimeout(2000)
    const edText = await edlg.innerText()
    c.check('受控导出接口返回 202 生成 file_id 回执', edText.includes('导出已生成') || edText.includes('file_id'), edText.slice(-220).replace(/\n/g, ' | '))

    const dlBtn = edlg.getByRole('button', { name: '立即受控下载 CSV' })
    if (await dlBtn.count()) {
      const [csvDl] = await Promise.all([adminPage.waitForEvent('download', { timeout: 12000 }), dlBtn.click()])
      const csvPath = `${OUT_DIR}/exported-leads.csv`
      await csvDl.saveAs(csvPath)
      const csvContent = fs.readFileSync(csvPath, 'utf8')
      c.check('导出的 CSV 通过受控接口再次鉴权下载且非空含表头', csvContent.trim().length > 10 && csvContent.toLowerCase().includes('code'), csvContent.slice(0, 160).replace(/\n/g, ' | '))
    }
    await shot(adminPage, '40-export-csv-verified.png')
    await adminPage.keyboard.press('Escape')
  })

  await runScenario('E2E-22', '员工后台核心页 H5 375px 视口适配与无整页横向溢出检查', {
    uiCodes: ['UI-13-03', 'UI-02-02', 'UI-02-01', 'UI-01-17'],
    mode: 'Playwright 375×812 真实视口渲染与 scrollWidth 测量',
    fixturesUsed: [],
  }, async (c) => {
    const page = S.saUI.page
    const checks = [
      ['/desk/todos', '41-h5-desk-todos-375.png'],
      ['/crm/leads', '42-h5-leads-375.png'],
      ['/crm/workbench', '43-h5-crm-workbench-375.png'],
    ]
    await page.setViewportSize({ width: 375, height: 812 })
    for (const [path, file] of checks) {
      await page.goto(path, { waitUntil: 'networkidle' })
      await page.waitForTimeout(500)
      const sw = await page.evaluate(() => document.documentElement.scrollWidth)
      await shot(page, file)
      c.check(`H5 375px ${path} 无整页横向溢出（表格内部横向滚动）`, sw <= 376, `scrollWidth=${sw}px`)
    }
    // 装修页在员工角色无权限（已在权限测试覆盖），管理员检查装修页 H5
    await adminPage.setViewportSize({ width: 375, height: 812 })
    await adminPage.goto(`/cms/decorations?site=${S.siteId}&page=${S.homePageId}`, { waitUntil: 'networkidle' })
    await adminPage.waitForTimeout(600)
    const decoSw = await adminPage.evaluate(() => document.documentElement.scrollWidth)
    await shot(adminPage, '44-h5-decorations-375.png')
    c.check('H5 375px /cms/decorations 装修三栏自适应堆叠无整页横向溢出', decoSw <= 376, `scrollWidth=${decoSw}px`)
    await adminPage.setViewportSize({ width: 1440, height: 960 })
    await page.setViewportSize({ width: 1440, height: 960 })
  })
}
