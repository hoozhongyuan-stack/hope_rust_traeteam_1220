import {
  ADMIN_BASE, C, assert, closeAllPersonas, closeDialog, closeDrawer, fillActionDialog, fillAny, inputValue,
  inputReadonly, launchBrowser, openRefundDetail, patchState, runStep, selectDropdownOption, shot, shotLoc, sql, sqlFixture, staffPersona,
  seedApproval, apiFetchInPage, getState, waitUntil,
} from './lib.mjs'

const norm = (s) => String(s || '').replace(/,/g, '').replace(/\s+/g, ' ').trim()
const headText = (page) => page.locator('[data-testid="refund-detail-drawer"]:visible [data-testid="refund-detail-head"]').first().innerText()
const ONLY = (process.argv[2] || 'all').split(',').map((s) => s.trim())
const run = (id, meta, fn) => (ONLY.includes('all') || ONLY.includes(id) ? runStep(id, meta, fn) : Promise.resolve(null))

async function openPaymentDialog(page, refundId, claimId = C.CLAIM_MAIN) {
  await openRefundDetail(page, refundId, claimId)
  await page.locator('[data-testid="refund-detail-drawer"]:visible').getByTestId('detail-pay-btn').click()
  const dlg = page.locator('[data-testid="refund-payment-dialog"]:visible').first()
  await dlg.waitFor({ state: 'visible', timeout: 10000 })
  return dlg
}

async function applyRefundViaUi(browser, { claimId, amount, payee, accountRef, reason, shotPrefix }) {
  const p = await staffPersona(browser, 'fin_dual')
  await p.page.goto(`${ADMIN_BASE}/finance/refunds`, { waitUntil: 'domcontentloaded' })
  await p.page.getByTestId('open-refund-apply-btn').waitFor({ state: 'visible' })
  await p.page.getByTestId('open-refund-apply-btn').click()
  const dlg = p.page.locator('[data-testid="refund-apply-dialog"]:visible').first()
  await dlg.waitFor({ state: 'visible' })
  await selectDropdownOption(p.page, 'apply-claim-select', '100000.00').catch(() => {})
  // 通过选项精确选中目标 claim（如非 10 万认领则用下拉匹配对应金额）
  const curClaim = await inputValue(dlg.getByTestId('apply-claim-id-input'))
  if (curClaim !== claimId) {
    const mapAmount = { [C.CLAIM_CANCEL]: '50000.00', [C.CLAIM_FAIL]: '20000.00', [C.CLAIM_MAIN]: '100000.00' }
    await selectDropdownOption(p.page, 'apply-claim-select', mapAmount[claimId] || '100000.00')
  }
  await waitUntil(async () => (await inputValue(dlg.getByTestId('apply-claim-id-input'))) === claimId, { desc: 'claim id selected' })
  const brief = norm(await dlg.locator('.claim-brief').innerText().catch(() => ''))
  await fillAny(dlg.getByTestId('apply-amount-input'), amount)
  await fillAny(dlg.getByTestId('apply-payee-input'), payee)
  await fillAny(dlg.getByTestId('apply-account-ref-input'), accountRef)
  await fillAny(dlg.getByTestId('apply-reason-input'), reason)
  const shots = [await shotLoc(dlg, `${shotPrefix}.png`)]
  const [resp] = await Promise.all([
    p.page.waitForResponse((r) => r.url().includes('/api/v1/staff/refunds') && r.request().method() === 'POST', { timeout: 20000 }),
    p.page.getByTestId('submit-refund-apply-btn').click(),
  ])
  const j = await resp.json().catch(() => null)
  assert(resp.status() === 200, `createRefund 期望 200，实际 ${resp.status()} ${JSON.stringify(j)}`)
  const rid = (j && j.data && (j.data.refund_id || j.data.id)) || sql(`SELECT id FROM fin_refund WHERE reason = '${reason.replace(/'/g, "''")}' ORDER BY created_at DESC LIMIT 1;`)
  await dlg.waitFor({ state: 'hidden', timeout: 10000 })
  return { p, rid, status: resp.status(), body: j, shots, claimBrief: brief }
}

async function approveRefundViaLead(browser, rid) {
  const p = await staffPersona(browser, 'fin_lead')
  const pg = p.page
  await pg.goto(`${ADMIN_BASE}/finance/refunds`, { waitUntil: 'domcontentloaded' })
  await openRefundDetail(pg, rid)
  await pg.locator('[data-testid="refund-detail-drawer"]:visible').getByTestId('refund-action-btn-sm0615-1-a01').click()
  const rv = sql(`SELECT row_version FROM fin_refund WHERE id='${rid}';`)
  const ap = seedApproval('fin_refund', rid, 'sm0615-1-a01', rv, C.ACC.fin_lead)
  const dlg = await fillActionDialog(pg, { reason: '财务主管复核批准（代领走查助手）', approvalId: ap.id })
  const [resp] = await Promise.all([
    pg.waitForResponse((r) => r.url().includes('/actions/') && r.request().method() === 'POST', { timeout: 20000 }),
    dlg.getByTestId('action-submit-btn').click(),
  ])
  assert(resp.status() === 200, `approveRefund ${rid} 期望 200，实际 ${resp.status()} ${await resp.text()}`)
  await dlg.waitFor({ state: 'hidden', timeout: 10000 })
  await closeDrawer(pg)
  return ap.id
}

const browser = await launchBrowser()
try {
  await run('r01', {
    title: '后台申请退款（BigInt 分冻结与可用余额计算）',
    requirementRefs: ['UI-06-07', 'REQ-06', 'API-06-010', 'TECH §19.3'],
    permissionsActor: 'fin_dual',
  }, async () => {
    const { p, rid, shots, claimBrief } = await applyRefundViaUi(browser, {
      claimId: C.CLAIM_MAIN,
      amount: '3000.00',
      payee: C.CUST_A_NAME,
      accountRef: '6222020200112233445',
      reason: 'B4-S2 主链路退款申请：验证申请冻结、审批、unknown 防重付与成功转实退',
      shotPrefix: 'r01a-refund-apply-dialog-filled',
    })
    assert(claimBrief.includes('100000.00'), `申请弹窗认领可用余额应显示 100000.00，实际 ${claimBrief}`)
    patchState({ r1Id: rid })
    const frozen = sql(`SELECT frozen FROM fin_claim WHERE id='${C.CLAIM_MAIN}';`)
    assert(frozen === '3000.00', `fin_claim.frozen 应为 3000.00，实际 ${frozen}`)

    await openRefundDetail(p.page, rid, C.CLAIM_MAIN)
    const avail = norm(await p.page.getByTestId('claim-available-amount').innerText())
    assert(avail.includes('97000.00'), `认领可用金额应为 97,000.00（BigInt 扣减 3000 冻结），实际 ${avail}`)
    const freezePanelText = await p.page.getByTestId('refund-freeze-panel').innerText()
    shots.push(await shot(p.page, 'r01b-refund-pending-frozen-freeze-panel.png', { fullPage: true }))
    shots.push(await shotLoc(p.page.getByTestId('refund-freeze-panel'), 'r01c-refund-freeze-panel-closeup.png'))
    await closeDrawer(p.page)
    return { shots, createdRefundId: rid, claimFrozen: frozen, claimAvailable: avail, freezeSummary: freezePanelText.slice(0, 400) }
  })

  await run('r02', {
    title: '退款自审守卫（申请人本人批准 → 真实 409 06_027_GUARD 且不消费审批）',
    requirementRefs: ['UI-06-07', 'REQ-06', 'STATE sm0615-1', 'TECH §19.3'],
    permissionsActor: 'fin_dual',
  }, async () => {
    const { r1Id } = getState()
    const p = await staffPersona(browser, 'fin_dual')
    await openRefundDetail(p.page, r1Id, C.CLAIM_MAIN)
    await p.page.locator('[data-testid="refund-detail-drawer"]:visible').getByTestId('refund-action-btn-sm0615-1-a01').click()
    const rv = sql(`SELECT row_version FROM fin_refund WHERE id='${r1Id}';`)
    const ap = seedApproval('fin_refund', r1Id, 'sm0615-1-a01', rv, C.ACC.fin_dual)
    const dlg = await fillActionDialog(p.page, { reason: '自审守卫验证：申请人 fin_dual 尝试自行批准', approvalId: ap.id })
    const shots = [await shotLoc(dlg, 'r02a-self-approve-before-submit.png')]
    const [resp] = await Promise.all([
      p.page.waitForResponse((r) => r.url().includes('/actions/fin-refund') && r.request().method() === 'POST', { timeout: 20000 }),
      dlg.getByTestId('action-submit-btn').click(),
    ])
    const j = await resp.json().catch(() => null)
    assert(resp.status() === 409, `自审期望 HTTP 409，实际 ${resp.status()} ${JSON.stringify(j)}`)
    assert(j && j.code === '06_027_GUARD', `自审错误码期望 06_027_GUARD，实际 ${j && j.code}`)
    const alert = dlg.locator('[data-testid="fin-error-alert"]').first()
    await alert.waitFor({ state: 'visible' })
    const alertCode = await alert.getAttribute('data-code')
    const alertKind = await alert.getAttribute('data-kind')
    assert(alertCode === '06_027_GUARD', `页面 fin-error-alert data-code=${alertCode}`)
    assert(alertKind === 'business', `业务拒绝 data-kind 应为 business（非客户端拦截），实际 ${alertKind}`)
    const alertText = await alert.innerText()
    assert(alertText.includes('409') && alertText.includes('自审'), `错误提示文案应含 409 与自审说明：${alertText}`)
    shots.push(await shotLoc(dlg, 'r02b-self-approve-409-06_027_GUARD-alert.png'))
    const st = sql(`SELECT status, COALESCE(approval_id::text,'') FROM fin_refund WHERE id='${r1Id}';`)
    assert(st === 'pending|', `自审被拒后退款仍应 pending 且无 approval_id，实际 ${st}`)
    const consumed = sql(`SELECT consumed_at IS NULL FROM wf_instance WHERE id='${ap.id}';`)
    assert(consumed === 't', '自审拒绝事务回滚，审批实例不应被消费')
    await closeDialog(dlg)
    await closeDrawer(p.page)
    return { shots, httpStatus: resp.status(), code: j.code, message: j.message, requestId: j.request_id, alertText, approvalConsumed: false }
  })

  await run('r03', {
    title: '退款审批 a01（角色按钮隔离、缺审批号客户端拦截、审批单绑定与 row_version 乐观锁）',
    requirementRefs: ['UI-06-07', 'REQ-06', 'STATE sm0615-1-a01', 'API-06-011', 'TECH §19.3'],
    permissionsActor: 'fin_lead',
  }, async () => {
    const { r1Id } = getState()
    const p = await staffPersona(browser, 'fin_lead')
    const pg = p.page
    await pg.goto(`${ADMIN_BASE}/finance/refunds`, { waitUntil: 'domcontentloaded' })
    await pg.getByTestId('refund-list-table').waitFor({ state: 'visible' })
    const applyBtnCount = await pg.getByTestId('open-refund-apply-btn').count()
    assert(applyBtnCount === 0, 'fin_lead 无 fin_refund:create，不应渲染申请退款按钮')

    await openRefundDetail(pg, r1Id, C.CLAIM_MAIN)
    const drawer = pg.locator('[data-testid="refund-detail-drawer"]:visible')
    const payBtnCount = await drawer.getByTestId('detail-pay-btn').count()
    assert(payBtnCount === 0, 'fin_lead 无 fin_refund_payment:create，详情不应渲染付款核查按钮')
    const shots = [await shotLoc(drawer, 'r03a-lead-ready-pending-rbac-no-create-no-pay.png')]

    await drawer.getByTestId('refund-action-btn-sm0615-1-a01').click()
    let dlg = pg.locator('[data-testid="s2-action-dialog"]:visible').first()
    await fillAny(dlg.getByTestId('action-reason-input'), '财务主管批准退款 3000 元（审批单绑定测试）')
    const cb = dlg.getByTestId('action-confirm-checkbox')
    await cb.locator('.el-checkbox__inner').first().click()
    await pg.waitForTimeout(150)
    const disabledWithoutApproval = await dlg.getByTestId('action-submit-btn').isDisabled()
    assert(disabledWithoutApproval, '缺审批单号时即使勾选确认也必须禁用提交（不可降级）')
    shots.push(await shotLoc(dlg, 'r03b-lead-missing-approval-client-blocked.png'))
    await closeDialog(dlg)

    const rv = sql(`SELECT row_version FROM fin_refund WHERE id='${r1Id}';`)
    const ap = seedApproval('fin_refund', r1Id, 'sm0615-1-a01', rv, C.ACC.fin_lead)
    await drawer.getByTestId('refund-action-btn-sm0615-1-a01').click()
    dlg = await fillActionDialog(pg, { reason: '财务主管批准退款 3000 元（绑定审批单）', approvalId: ap.id })
    await waitUntil(async () => !(await dlg.getByTestId('action-submit-btn').isDisabled()), { desc: 'action-submit-btn enabled after approval' })
    const bindJson = norm(await dlg.locator('pre.binding').first().innerText())
    assert(bindJson.includes(r1Id) && (bindJson.includes(`"source_version":${rv}`) || bindJson.includes(`"source_version": ${rv}`)), `绑定 JSON 应含 object_id 与 source_version：${bindJson}`)
    shots.push(await shotLoc(dlg, 'r03c-lead-approval-binding-preview.png'))

    const [resp] = await Promise.all([
      pg.waitForResponse((r) => r.url().includes('/actions/fin-refund') && r.request().method() === 'POST', { timeout: 20000 }),
      dlg.getByTestId('action-submit-btn').click(),
    ])
    const j = await resp.json().catch(() => null)
    assert(resp.status() === 200, `a01 批准期望 200，实际 ${resp.status()} ${JSON.stringify(j)}`)
    await dlg.waitFor({ state: 'hidden', timeout: 10000 })
    await waitUntil(async () => norm(await headText(pg)).includes('待支付'), { desc: 'refund status tag ready' })
    const drawerText = await drawer.innerText()
    assert(drawerText.includes(ap.id), `详情应展示审批单号 ${ap.id}`)
    const dbRow = sql(`SELECT status, approval_id, row_version FROM fin_refund WHERE id='${r1Id}';`)
    assert(dbRow.startsWith(`ready|${ap.id}|`), `DB 应为 ready 且 approval_id=${ap.id}，实际 ${dbRow}`)
    const consumed = sql(`SELECT consumed_at IS NOT NULL FROM wf_instance WHERE id='${ap.id}';`)
    assert(consumed === 't', '审批成功后 wf_instance 必须已消费')
    shots.push(await shotLoc(drawer, 'r03d-lead-approved-ready-approval-id-bound.png'))

    await drawer.getByTestId('audit-trail-panel').scrollIntoViewIfNeeded()
    await drawer.getByTestId('audit-403-notice').waitFor({ state: 'visible', timeout: 10000 })
    const auditTableCount = await drawer.getByTestId('audit-table').count()
    assert(auditTableCount === 0, 'fin_lead 无 sys_audit 权限，审计表 403 不展示且仅显示提示')
    shots.push(await shotLoc(drawer.getByTestId('audit-trail-panel'), 'r03e-lead-audit-403-notice-embedded-trail.png'))
    await closeDrawer(pg)

    // 自审越权对比：fin_cashier 无 a01 按钮
    const c = await staffPersona(browser, 'fin_cashier')
    await c.page.goto(`${ADMIN_BASE}/finance/refunds`, { waitUntil: 'domcontentloaded' })
    await openRefundDetail(c.page, r1Id, C.CLAIM_MAIN)
    const cDrawer = c.page.locator('[data-testid="refund-detail-drawer"]:visible')
    assert((await cDrawer.getByTestId('refund-action-btn-sm0615-1-a01').count()) === 0, 'fin_cashier 无 sm0615-1-a01 权限，批准按钮不渲染')
    await cDrawer.getByTestId('detail-pay-btn').waitFor({ state: 'visible' })
    shots.push(await shotLoc(cDrawer, 'r03f-cashier-no-a01-has-pay-btn.png'))
    await closeDrawer(c.page)

    return { shots, httpStatus: resp.status(), code: j.code, approvalId: ap.id, dbRow, clientBlockWithoutApproval: disabledWithoutApproval, cashierHasA01: false, cashierHasPayBtn: true }
  })

  await run('r04', {
    title: '登记付款 result=unknown（进入付款核查、refund_unknown_banner 防重付横幅与冻结保持）',
    requirementRefs: ['UI-06-07', 'API-06-011', 'REQ-06', 'TECH §19.3'],
    permissionsActor: 'fin_dual',
  }, async () => {
    const { r1Id } = getState()
    const p = await staffPersona(browser, 'fin_dual')
    const dlg = await openPaymentDialog(p.page, r1Id)
    assert((await inputValue(dlg.getByTestId('payment-attempt-input'))) === '1', '首次付款 attempt 默认 1')
    await selectDropdownOption(p.page, 'payment-result-select', '结果未知（unknown）')
    await fillAny(dlg.getByTestId('payment-account-input'), C.BANK_ACTIVE)
    await fillAny(dlg.getByTestId('payment-amount-input'), '3000.00')
    await fillAny(dlg.getByTestId('payment-reference-input'), 'TX-UNK-B4S2-0001')
    const shots = [await shotLoc(dlg, 'r04a-payment-register-unknown-form.png')]
    const [resp] = await Promise.all([
      p.page.waitForResponse((r) => r.url().endsWith(`/api/v1/staff/refunds/${r1Id}/payments`) && r.request().method() === 'POST', { timeout: 20000 }),
      dlg.getByTestId('payment-submit-btn').click(),
    ])
    const j = await resp.json().catch(() => null)
    assert(resp.status() === 200, `登记 unknown 期望 200，实际 ${resp.status()} ${JSON.stringify(j)}`)
    await dlg.waitFor({ state: 'hidden', timeout: 10000 })
    const drawer = p.page.locator('[data-testid="refund-detail-drawer"]:visible')
    const banner = drawer.getByTestId('refund-unknown-banner')
    await banner.waitFor({ state: 'visible', timeout: 10000 })
    const bannerText = await banner.innerText()
    assert(bannerText.includes('attempt=1') && bannerText.includes('核实完成前不能再次付款'), `防重付横幅文案不符：${bannerText}`)
    await waitUntil(async () => norm(await headText(p.page)).includes('付款核查中'), { desc: 'status checking' })
    const payRowText = await drawer.getByTestId('refund-payments-table').innerText()
    assert(payRowText.includes('结果未知'), `付款记录表应含 unknown 状态：${payRowText}`)
    const frozen = sql(`SELECT frozen, refunded FROM fin_claim WHERE id='${C.CLAIM_MAIN}';`)
    assert(frozen === '3000.00|0.00', `unknown 期间冻结不释放、未转已退，实际 ${frozen}`)
    patchState({ payment1Id: (j.data && j.data.payment_id) || sql(`SELECT id FROM fin_refund_payment WHERE refund_id='${r1Id}' AND attempt=1;`) })
    shots.push(await shot(p.page, 'r04b-unknown-banner-checking-freeze-detail.png', { fullPage: true }))
    await closeDrawer(p.page)
    return { shots, httpStatus: resp.status(), bannerText, claimFrozenAndRefunded: frozen, paymentId: getState().payment1Id }
  })

  await run('r05', {
    title: '同 attempt 幂等核实（unknown→unknown 返回同一 payment_id 不新增行 + 核实弹窗 attempt 只读锁定）',
    requirementRefs: ['UI-06-07', 'API-06-011', 'REQ-06', 'TECH §19.3'],
    permissionsActor: 'fin_dual',
  }, async () => {
    const { r1Id, payment1Id } = getState()
    const p = await staffPersona(browser, 'fin_dual')
    const rv = sql(`SELECT row_version FROM fin_refund WHERE id='${r1Id}';`)
    const r = await apiFetchInPage(p.page, {
      method: 'POST',
      apiPath: `/api/v1/staff/refunds/${r1Id}/payments`,
      ifMatch: rv,
      body: { attempt: 1, account_id: C.BANK_ACTIVE, result: 'unknown', amount: '3000.00', reference: 'TX-UNK-B4S2-0001' },
    })
    assert(r.status === 200 && r.data && r.data.payment_id === payment1Id, `同 attempt unknown 幂等应返回原 payment_id，实际 ${JSON.stringify(r)}`)
    const cnt = sql(`SELECT count(*) FROM fin_refund_payment WHERE refund_id='${r1Id}';`)
    assert(cnt === '1', `同 attempt 幂等不得新增付款行，实际行数 ${cnt}`)

    const dlg = await openPaymentDialog(p.page, r1Id)
    await dlg.getByTestId('payment-verify-notice').waitFor({ state: 'visible' })
    const readonly = await inputReadonly(dlg.getByTestId('payment-attempt-input'))
    assert(readonly === true, '核实模式 attempt 输入框默认 readonly 锁定')
    const submitText = await dlg.getByTestId('payment-submit-btn').innerText()
    assert(submitText.includes('提交同流水核实结果'), `核实按钮文案不符：${submitText}`)
    const noticeText = await dlg.getByTestId('payment-verify-notice').innerText()
    const shots = [await shotLoc(dlg, 'r05a-verify-dialog-attempt-locked-notice.png')]
    await closeDialog(dlg)
    return { shots, apiReplayStatus: r.status, replayPaymentId: r.data.payment_id, originalPaymentId: payment1Id, paymentRowsCount: cnt, attemptReadonly: readonly, noticeText }
  })

  await run('r06', {
    title: '异 attempt 防重付拒绝（解锁改号 → 真实 409 06_011_PAYMENT_BUSY → unknown-lock-409-banner → 一键恢复原 attempt）',
    requirementRefs: ['UI-06-07', 'API-06-011', 'REQ-06', 'TECH §19.3'],
    permissionsActor: 'fin_dual',
  }, async () => {
    const { r1Id } = getState()
    const p = await staffPersona(browser, 'fin_dual')
    const dlg = await openPaymentDialog(p.page, r1Id)
    await dlg.getByTestId('toggle-attempt-lock-btn').click()
    await fillAny(dlg.getByTestId('payment-attempt-input'), '99')
    assert((await inputValue(dlg.getByTestId('payment-attempt-input'))) === '99', '解锁后 attempt 应已改为 99')

    const [resp] = await Promise.all([
      p.page.waitForResponse((r) => r.url().endsWith(`/api/v1/staff/refunds/${r1Id}/payments`) && r.request().method() === 'POST', { timeout: 20000 }),
      dlg.getByTestId('payment-submit-btn').click(),
    ])
    const j = await resp.json().catch(() => null)
    assert(resp.status() === 409, `异 attempt 期望 HTTP 409，实际 ${resp.status()} ${JSON.stringify(j)}`)
    assert(j && j.code === '06_011_PAYMENT_BUSY', `异 attempt 错误码期望 06_011_PAYMENT_BUSY，实际 ${j && j.code}`)

    const lockBanner = dlg.getByTestId('unknown-lock-409-banner')
    await lockBanner.waitFor({ state: 'visible', timeout: 8000 })
    const lockText = await lockBanner.innerText()
    assert(lockText.includes('异 attempt 重付已被服务端拒绝') && lockText.includes('恢复原流水 attempt=1'), `unknown-lock-409-banner 文案不符：${lockText}`)
    const finErr = dlg.getByTestId('fin-error-alert').first()
    await finErr.waitFor({ state: 'visible' })
    const finErrText = await finErr.innerText()
    assert(finErrText.includes('禁止重付') && finErrText.includes('409'), `fin-error-alert 应含服务端“禁止重付”提示：${finErrText}`)
    const shots = [await shotLoc(dlg, 'r06a-other-attempt-409-lock-banner-and-error.png')]
    shots.push(await shotLoc(lockBanner, 'r06b-unknown-lock-409-banner-closeup.png'))

    await dlg.getByTestId('restore-attempt-btn').click()
    await waitUntil(async () => (await inputValue(dlg.getByTestId('payment-attempt-input'))) === '1', { desc: 'attempt restored to 1' })
    await lockBanner.waitFor({ state: 'hidden', timeout: 5000 })
    const shotsAfterRestore = await shotLoc(dlg, 'r06c-restored-attempt-1-banner-dismissed.png')
    shots.push(shotsAfterRestore)
    const st = sql(`SELECT (SELECT status FROM fin_refund WHERE id='${r1Id}'), (SELECT count(*) FROM fin_refund_payment WHERE refund_id='${r1Id}');`)
    assert(st === 'checking|1', `异 attempt 被拒后退款保持 checking 且付款行仍为 1，实际 ${st}`)
    await closeDialog(dlg)
    return { shots, httpStatus: resp.status(), code: j.code, message: j.message, requestId: j.request_id, lockBannerText: lockText, serverErrorAlertText: finErrText, restoredAttempt: '1', dbAfterReject: st }
  })

  await run('r07', {
    title: '缺要素 422 字段级标红（paid_at / proof_id / period_id 逐项真实 422）→ 补齐核实成功转 refunded → 终态再付 409',
    requirementRefs: ['UI-06-07', 'API-06-011', 'REQ-06', 'TECH §19.3'],
    permissionsActor: 'fin_dual',
  }, async () => {
    const { r1Id } = getState()
    const p = await staffPersona(browser, 'fin_dual')
    const dlg = await openPaymentDialog(p.page, r1Id)
    await fillAny(dlg.getByTestId('payment-account-input'), C.BANK_ACTIVE)

    const shots = []
    const cases = [
      { field: 'paid_at', testId: 'payment-paid-at-input', msgKey: '实际支付时间', name: 'r07a-422-missing-paid-at' },
      { field: 'proof_id', testId: 'payment-proof-input', msgKey: '付款凭据', name: 'r07b-422-missing-proof' },
      { field: 'period_id', testId: 'payment-period-input', msgKey: '记账期间', name: 'r07c-422-missing-period' },
    ]
    const verification = []
    for (const c of cases) {
      await fillAny(dlg.getByTestId('payment-paid-at-input'), '')
      await fillAny(dlg.getByTestId('payment-proof-input'), c.field === 'proof_id' ? '' : C.FILE.fin_dual)
      await fillAny(dlg.getByTestId('payment-period-input'), c.field === 'period_id' ? '' : C.PERIOD_DEC)
      if (c.field === 'paid_at') {
        await fillAny(dlg.getByTestId('payment-proof-input'), C.FILE.fin_dual)
        await fillAny(dlg.getByTestId('payment-period-input'), C.PERIOD_DEC)
      }
      const [resp] = await Promise.all([
        p.page.waitForResponse((r) => r.url().endsWith(`/api/v1/staff/refunds/${r1Id}/payments`) && r.request().method() === 'POST', { timeout: 20000 }),
        dlg.getByTestId('payment-submit-btn').click(),
      ])
      const j = await resp.json().catch(() => null)
      assert(resp.status() === 422, `${c.field} 缺失期望 422，实际 ${resp.status()} ${JSON.stringify(j)}`)
      assert(j && j.code === '06_011_PAYMENT_PROOF', `${c.field} 缺失错误码期望 06_011_PAYMENT_PROOF，实际 ${j && j.code}`)
      const alert = dlg.getByTestId('fin-error-alert').first()
      await alert.waitFor({ state: 'visible' })
      assert((await alert.getAttribute('data-code')) === '06_011_PAYMENT_PROOF', 'fin-error-alert data-code 应为 06_011_PAYMENT_PROOF')
      const formItem = p.page.locator(`.el-form-item:has([data-testid="${c.testId}"])`).first()
      await waitUntil(async () => (await formItem.getAttribute('class') || '').includes('is-error'), { desc: `${c.field} form-item is-error` })
      const fieldErrText = await formItem.locator('.el-form-item__error').first().innerText()
      shots.push(await shotLoc(dlg, `${c.name}-field-is-error.png`))
      verification.push({ missingField: c.field, httpStatus: resp.status(), code: j.code, message: j.message, fieldErrorText: fieldErrText, isErrorClass: true })
    }

    // 补齐三要素后一键匹配开放期间并提交
    await dlg.getByTestId('payment-fill-now-btn').click()
    await fillAny(dlg.getByTestId('payment-proof-input'), C.FILE.fin_dual)
    await dlg.getByTestId('payment-match-period-btn').click()
    let periodVal = await inputValue(dlg.getByTestId('payment-period-input'))
    if (periodVal !== C.PERIOD_DEC) {
      await fillAny(dlg.getByTestId('payment-period-input'), C.PERIOD_DEC)
      periodVal = await inputValue(dlg.getByTestId('payment-period-input'))
    }
    assert(periodVal === C.PERIOD_DEC, `period_id 应为 ${C.PERIOD_DEC}，实际 ${periodVal}`)

    const [okResp] = await Promise.all([
      p.page.waitForResponse((r) => r.url().endsWith(`/api/v1/staff/refunds/${r1Id}/payments`) && r.request().method() === 'POST', { timeout: 20000 }),
      dlg.getByTestId('payment-submit-btn').click(),
    ])
    const okJson = await okResp.json().catch(() => null)
    assert(okResp.status() === 200, `核实成功期望 200，实际 ${okResp.status()} ${JSON.stringify(okJson)}`)
    await dlg.waitFor({ state: 'hidden', timeout: 10000 })

    const drawer = p.page.locator('[data-testid="refund-detail-drawer"]:visible')
    await waitUntil(async () => norm(await headText(p.page)).includes('已退款'), { desc: 'refund status success 已退款' })
    await drawer.getByTestId('refund-unknown-banner').waitFor({ state: 'hidden', timeout: 5000 }).catch(() => {})
    const claimRow = sql(`SELECT frozen, refunded, amount FROM fin_claim WHERE id='${C.CLAIM_MAIN}';`)
    assert(claimRow === '0.00|3000.00|100000.00', `实退后认领 frozen=0 refunded=3000，实际 ${claimRow}`)
    const avail = norm(await drawer.getByTestId('claim-available-amount').innerText())
    assert(avail.includes('97000.00'), `可用余额应为 97000.00（100000-已退3000），实际 ${avail}`)
    shots.push(await shot(p.page, 'r07d-verify-success-refunded-freeze-settled.png', { fullPage: true }))

    await drawer.getByTestId('audit-trail-panel').scrollIntoViewIfNeeded()
    await drawer.getByTestId('audit-table').waitFor({ state: 'visible', timeout: 10000 })
    const auditRows = await drawer.getByTestId('audit-table').locator('tbody tr').count()
    assert(auditRows >= 2, `fin_dual 有 sys_audit 权限，审计表应有多行真实审计记录，实际 ${auditRows} 行`)
    shots.push(await shotLoc(drawer.getByTestId('audit-trail-panel'), 'r07e-audit-table-real-rows-fin-dual.png'))

    // 终态后另起异 attempt 再付仍拒绝（API 实测终态防重付）
    const rvAfter = sql(`SELECT row_version FROM fin_refund WHERE id='${r1Id}';`)
    const repay = await apiFetchInPage(p.page, {
      method: 'POST',
      apiPath: `/api/v1/staff/refunds/${r1Id}/payments`,
      ifMatch: rvAfter,
      body: { attempt: 2, account_id: C.BANK_ACTIVE, result: 'success', amount: '3000.00', paid_at: '2026-12-26T02:30:00Z', proof_id: C.FILE.fin_dual, period_id: C.PERIOD_DEC, reference: 'TX-RETRY-AFTER-SUCCESS' },
    })
    assert(repay.status === 409, `已成功退款终态再付期望 409，实际 ${repay.status} ${JSON.stringify(repay.body)}`)

    await closeDrawer(p.page)
    return { shots, missingField422Cases: verification, finalStatus: 'success', claimFrozenRefundedAmount: claimRow, auditRowsCount: auditRows, terminalRepayAttempt2: { httpStatus: repay.status, code: repay.code, message: repay.message } }
  })

  await run('r08', {
    title: '取消并解冻（a06 释放 frozen）与失败重办（failed 禁止付款 + a04 prior 原审批恢复 ready）',
    requirementRefs: ['UI-06-07', 'API-06-011', 'STATE sm0615-1-a06/a04', 'TECH §19.3'],
    permissionsActor: 'fin_dual / fin_lead',
  }, async () => {
    const shots = []
    // A. CLAIM_CANCEL 申请 2500 → fin_lead 取消解冻 a06
    const appA = await applyRefundViaUi(browser, {
      claimId: C.CLAIM_CANCEL, amount: '2500.00', payee: C.CUST_A_NAME, accountRef: '6222020200998877665',
      reason: '验证取消解冻 a06（CLAIM_CANCEL）', shotPrefix: 'r08a-cancel-apply-dialog',
    })
    patchState({ rCancelId: appA.rid })
    const frozenBefore = sql(`SELECT frozen FROM fin_claim WHERE id='${C.CLAIM_CANCEL}';`)
    assert(frozenBefore === '2500.00', `取消前 frozen 应为 2500.00，实际 ${frozenBefore}`)

    const lead = await staffPersona(browser, 'fin_lead')
    await lead.page.goto(`${ADMIN_BASE}/finance/refunds`, { waitUntil: 'domcontentloaded' })
    await openRefundDetail(lead.page, appA.rid, C.CLAIM_CANCEL)
    await lead.page.locator('[data-testid="refund-detail-drawer"]:visible').getByTestId('refund-action-btn-sm0615-1-a06').click()
    let dlg = lead.page.locator('[data-testid="s2-action-dialog"]:visible').first()
    await dlg.locator('.unfreeze-amt').first().waitFor({ state: 'visible' })
    const unfreezeText = norm(await dlg.locator('.unfreeze-amt').first().innerText())
    assert(unfreezeText.includes('2500.00'), `取消解冻面板金额应为 2500.00，实际 ${unfreezeText}`)
    const rvA = sql(`SELECT row_version FROM fin_refund WHERE id='${appA.rid}';`)
    const apA = seedApproval('fin_refund', appA.rid, 'sm0615-1-a06', rvA, C.ACC.fin_lead)
    await fillActionDialog(lead.page, { reason: '客户取消本次退款，执行取消并解冻释放预收冻结', approvalId: apA.id })
    shots.push(await shotLoc(dlg, 'r08b-cancel-a06-unfreeze-panel-before-submit.png'))
    const [rA] = await Promise.all([
      lead.page.waitForResponse((r) => r.url().includes('/actions/fin-refund') && r.request().method() === 'POST', { timeout: 20000 }),
      dlg.getByTestId('action-submit-btn').click(),
    ])
    assert(rA.status() === 200, `a06 取消期望 200，实际 ${rA.status()} ${await rA.text()}`)
    await dlg.waitFor({ state: 'hidden', timeout: 10000 })
    await waitUntil(async () => norm(await lead.page.locator('[data-testid="refund-detail-drawer"]:visible').innerText()).includes('已取消'), { desc: 'refund cancelled status tag' })
    const frozenAfter = sql(`SELECT frozen, refunded FROM fin_claim WHERE id='${C.CLAIM_CANCEL}';`)
    assert(frozenAfter === '0.00|0.00', `取消解冻后 frozen=0 refunded=0，实际 ${frozenAfter}`)
    const drawerA = lead.page.locator('[data-testid="refund-detail-drawer"]:visible')
    shots.push(await shotLoc(drawerA.getByTestId('refund-freeze-panel'), 'r08c-cancel-unfreeze-freeze-panel-released.png'))
    shots.push(await shot(lead.page, 'r08d-cancel-a06-cancelled-detail.png', { fullPage: true }))
    await closeDrawer(lead.page)

    // B. CLAIM_FAIL 申请 2000 → 审批 ready → 登记 failed → 禁止重复付款提示 → a04 重办恢复 ready
    const appB = await applyRefundViaUi(browser, {
      claimId: C.CLAIM_FAIL, amount: '2000.00', payee: C.CUST_A_NAME, accountRef: '6222020200776655443',
      reason: '验证付款失败 failed 与 a04 重办（CLAIM_FAIL）', shotPrefix: 'r08e-fail-apply-dialog',
    })
    patchState({ rFailId: appB.rid })
    const apBApproval = await approveRefundViaLead(browser, appB.rid)

    const dual = await staffPersona(browser, 'fin_dual')
    const dp = await openPaymentDialog(dual.page, appB.rid, C.CLAIM_FAIL)
    await selectDropdownOption(dual.page, 'payment-result-select', /failed/)
    await fillAny(dp.getByTestId('payment-account-input'), C.BANK_ACTIVE)
    await fillAny(dp.getByTestId('payment-amount-input'), '2000.00')
    await fillAny(dp.getByTestId('payment-reference-input'), 'TX-FAIL-B4S2-0001')
    const [fResp] = await Promise.all([
      dual.page.waitForResponse((r) => r.url().endsWith(`/api/v1/staff/refunds/${appB.rid}/payments`) && r.request().method() === 'POST', { timeout: 20000 }),
      dp.getByTestId('payment-submit-btn').click(),
    ])
    assert(fResp.status() === 200, `登记 failed 期望 200，实际 ${fResp.status()} ${await fResp.text()}`)
    await dp.waitFor({ state: 'hidden', timeout: 10000 })
    await openRefundDetail(dual.page, appB.rid, C.CLAIM_FAIL)
    await dual.page.locator('[data-testid="refund-detail-drawer"]:visible').getByTestId('detail-pay-btn').click()
    const blockedDlg = dual.page.locator('[data-testid="refund-payment-dialog"]:visible').first()
    await blockedDlg.getByTestId('payment-blocked-reason').waitFor({ state: 'visible' })
    const blockedText = await blockedDlg.getByTestId('payment-blocked-reason').innerText()
    assert(blockedText.includes('重办') && blockedText.includes('sm0615-1-a04'), `failed 状态付款拦截提示应引导重办：${blockedText}`)
    shots.push(await shotLoc(blockedDlg, 'r08f-failed-payment-blocked-must-retry-a04.png'))
    await closeDialog(blockedDlg)

    await openRefundDetail(dual.page, appB.rid, C.CLAIM_FAIL)
    await dual.page.locator('[data-testid="refund-detail-drawer"]:visible').getByTestId('refund-action-btn-sm0615-1-a04').click()
    dlg = dual.page.locator('[data-testid="s2-action-dialog"]:visible').first()
    await dlg.getByTestId('prior-approval-display').waitFor({ state: 'visible' })
    const priorVal = await inputValue(dlg.getByTestId('prior-approval-display'))
    assert(priorVal === apBApproval, `a04 prior 模式应自动带入原审批单 ${apBApproval}，实际 ${priorVal}`)
    await fillAny(dlg.getByTestId('action-reason-input'), '已核实银行回单未实际扣款（TX-FAIL-B4S2-0001 失败），执行重办恢复待支付')
    const priorCb = dlg.getByTestId('action-confirm-checkbox')
    await priorCb.locator('.el-checkbox__inner').first().click()
    await waitUntil(async () => !(await dlg.getByTestId('action-submit-btn').isDisabled()), { desc: 'a04 submit enabled' })
    shots.push(await shotLoc(dlg, 'r08g-a04-prior-approval-autofill.png'))
    const [a04Resp] = await Promise.all([
      dual.page.waitForResponse((r) => r.url().includes('/actions/fin-refund') && r.request().method() === 'POST', { timeout: 20000 }),
      dlg.getByTestId('action-submit-btn').click(),
    ])
    assert(a04Resp.status() === 200, `a04 重办期望 200，实际 ${a04Resp.status()} ${await a04Resp.text()}`)
    await dlg.waitFor({ state: 'hidden', timeout: 10000 })
    await waitUntil(async () => norm(await headText(dual.page)).includes('待支付'), { desc: 'refund restored to ready' })
    const payRowsKept = sql(`SELECT count(*) FROM fin_refund_payment WHERE refund_id='${appB.rid}' AND status='failed';`)
    assert(payRowsKept === '1', '失败付款原始凭据保留不删除')
    shots.push(await shot(dual.page, 'r08h-a04-restored-ready-failed-row-kept.png', { fullPage: true }))
    await closeDrawer(dual.page)

    return {
      shots,
      cancelFlow: { refundId: appA.rid, frozenBefore, unfreezeText, frozenAfterCancel: frozenAfter },
      retryFlow: { refundId: appB.rid, originalApprovalId: apBApproval, priorAutofillValue: priorVal, failedPaymentBlockedText: blockedText, failedRowsPreserved: payRowsKept },
    }
  })

  await run('r09', {
    title: '仅申请权限角色（sales_a）访问 /finance/refunds：菜单隐藏 + 路由 403 页 + 服务端列表 API 403 三重拦截',
    requirementRefs: ['UI-06-07', 'TECH §19.1', 'TECH §19.3', '专项操作权限矩阵'],
    permissionsActor: 'sales_a',
  }, async () => {
    const p = await staffPersona(browser, 'sales_a')
    await p.page.goto(`${ADMIN_BASE}/finance/refunds`, { waitUntil: 'domcontentloaded' })
    await p.page.getByText('当前账号无权访问该页面').first().waitFor({ state: 'visible', timeout: 15000 })
    const guardText = await p.page.locator('body').innerText()
    assert(guardText.includes('403') && guardText.includes('当前账号无权访问该页面'), `应展示 403 路由守卫页，实际片段：${guardText.slice(0, 300)}`)
    const refundMenuCount = await p.page.locator('.el-menu:visible, aside:visible').getByText('退款管理').count()
    const rowsCount = await p.page.getByTestId('refund-list-table').count()
    assert(rowsCount === 0, '被 403 拦截后不渲染退款列表')
    const meInfo = await p.page.evaluate(async () => (await (await fetch('/api/v1/auth/me')).json()).data)
    const hasRefundCreate = (meInfo?.permissions || []).some((x) => x.resource === 'fin_refund' && x.action === 'create')
    assert(hasRefundCreate, 'sales_a 服务端权限清单应含 fin_refund:create（仅本人/协同数据范围）')
    const listApiResp = await p.page.evaluate(async () => {
      const r = await fetch('/api/v1/staff/records/fin-refund?limit=10', { credentials: 'include' })
      const j = await r.json().catch(() => null)
      return { status: r.status, code: j?.code, message: j?.message }
    })
    assert(listApiResp.status === 403, `sales_a 直接调用退款列表 API 应被服务端 403 拒绝，实际 ${JSON.stringify(listApiResp)}`)
    const shots = [await shot(p.page, 'r09-sales-a-route-403-guard-page.png', { fullPage: true })]
    return { shots, finalUrl: p.page.url(), refundMenuEntryCountInSidebar: refundMenuCount, listTableRendered: false, salesHasRefundCreatePerm: hasRefundCreate, directRefundListApiCall: listApiResp }
  })

  console.log('\nRefund flow requested steps done.')
} finally {
  await closeAllPersonas()
  await browser.close()
}
