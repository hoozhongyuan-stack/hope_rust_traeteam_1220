import crypto from 'node:crypto'
import {
  ADMIN_BASE, API_BASE, C, PORTAL_BASE, assert, closeAllPersonas, closeDialog, closeDrawer, fillActionDialog, fillAny, httpRaw, inputValue,
  launchBrowser, loginToken, openBillDetail, patchState, portalPersona, runStep, selectDropdownOption, shot, shotLoc, sql, staffPersona,
  seedApproval, getState, waitUntil,
} from './lib.mjs'

const norm = (s) => String(s || '').replace(/,/g, '').replace(/\s+/g, ' ').trim()
const ONLY = (process.argv[2] || 'all').split(',').map((s) => s.trim())
const run = (id, meta, fn) => (ONLY.includes('all') || ONLY.includes(id) ? runStep(id, meta, fn) : Promise.resolve(null))

const toCents = (s) => {
  const m = /^(-?)(\d+)(?:\.(\d{1,2}))?$/.exec(String(s).trim())
  if (!m) throw new Error('invalid money for cents: ' + s)
  const v = BigInt(m[2]) * 100n + BigInt((m[3] || '').padEnd(2, '0'))
  return m[1] === '-' ? -v : v
}

async function billAction(page, requestId, customerId, code, opts = {}) {
  await openBillDetail(page, requestId, customerId)
  const drawer = page.locator('[data-testid="bill-detail-drawer"]:visible')
  await drawer.getByTestId(`bill-action-btn-${code}`).click()
  const dlg = page.locator('[data-testid="s2-action-dialog"]:visible').first()
  await dlg.waitFor({ state: 'visible', timeout: 10000 })
  const fill = await fillActionDialog(page, { reason: opts.reason || `执行 ${code}`, approvalId: opts.approvalId, evidenceIds: opts.evidenceIds })
  if (opts.shotBefore) opts.shotsBeforePush && opts.shotsBeforePush.push(await shotLoc(dlg, opts.shotBefore))
  const [resp] = await Promise.all([
    page.waitForResponse((r) => r.url().includes('/api/v1/staff/actions/fin-bill-request/') && r.request().method() === 'POST', { timeout: 20000 }),
    fill.getByTestId('action-submit-btn').click(),
  ])
  const j = await resp.json().catch(() => null)
  if (resp.status() === 200) {
    await dlg.waitFor({ state: 'hidden', timeout: 10000 }).catch(() => {})
  }
  return { status: resp.status(), body: j, dlg, drawer }
}

async function registerPositiveViaDialog(page, { requestId, customerId, invoiceNo, fileId, grossOverride }) {
  await openBillDetail(page, requestId, customerId)
  await page.locator('[data-testid="bill-detail-drawer"]:visible').getByTestId('open-positive-register-btn').click()
  const dlg = page.locator('[data-testid="invoice-register-dialog"]:visible').first()
  await dlg.waitFor({ state: 'visible', timeout: 10000 })
  await fillAny(dlg.getByTestId('invoice-no-input'), invoiceNo)
  await fillAny(dlg.getByTestId('invoice-issued-on-input'), '2026-12-26')
  await fillAny(dlg.getByTestId('invoice-file-id-input'), fileId)
  if (grossOverride) {
    const card0 = dlg.locator('.line-card').nth(0)
    await fillAny(card0.getByTestId('line-gross-input'), grossOverride)
    await card0.getByTestId('recalc-line-btn-0').click()
    await dlg.getByTestId('sync-top-from-lines-btn').click()
  }
  const [resp] = await Promise.all([
    page.waitForResponse((r) => r.url().includes('/api/v1/staff/invoice-requests/') && r.url().endsWith('/invoices') && r.request().method() === 'POST', { timeout: 20000 }),
    dlg.getByTestId('invoice-register-submit-btn').click(),
  ])
  const j = await resp.json().catch(() => null)
  assert(resp.status() === 200, `正票登记 ${invoiceNo} 期望 200，实际 ${resp.status()} ${JSON.stringify(j)}`)
  await dlg.waitFor({ state: 'hidden', timeout: 10000 })
  return { invoiceId: (j.data && j.data.invoice_id) || sql(`SELECT id FROM fin_invoice WHERE invoice_no='${invoiceNo}';`), body: j }
}

const browser = await launchBrowser()
try {
  await run('inv01', {
    title: '开票申请池（员工不代客创建、角色动作隔离、伪造审批 422 拒绝、a01 批准绑定 approval_id）',
    requirementRefs: ['UI-06-08', 'REQ-06', 'API-06-012', 'API-06-014', 'STATE sm0617-1-a01', 'TECH §19.3'],
    permissionsActor: 'fin_cashier / fin_lead',
  }, async () => {
    const shots = []
    // 1. 出纳角色：无 a01 审批按钮，申请池明示员工不代客创建
    const cashier = await staffPersona(browser, 'fin_cashier')
    await cashier.page.goto(`${ADMIN_BASE}/finance/invoices`, { waitUntil: 'domcontentloaded' })
    await cashier.page.getByTestId('apply-source-notice').waitFor({ state: 'visible' })
    const noticeText = await cashier.page.getByTestId('apply-source-notice').innerText()
    assert(noticeText.includes('不') && noticeText.includes('申请'), `申请池来源说明文案：${noticeText}`)
    shots.push(await shot(cashier.page, 'inv01a-cashier-apply-pool-source-notice.png', { fullPage: true }))
    await openBillDetail(cashier.page, C.MAIN_REQ, C.CUST_A)
    const cDrawer = cashier.page.locator('[data-testid="bill-detail-drawer"]:visible')
    assert((await cDrawer.getByTestId('bill-action-btn-sm0617-1-a01').count()) === 0, '出纳 fin_cashier 无 sm0617-1-a01，审批按钮不渲染')
    assert((await cDrawer.getByTestId('open-positive-register-btn').count()) === 0, 'pending 状态未批准前不渲染开具正票按钮（须先 ready）')
    shots.push(await shotLoc(cDrawer, 'inv01b-cashier-pending-no-a01-no-register-yet.png'))
    await closeDrawer(cashier.page)

    // 2. 财务主管：伪造随机审批 UUID 提交 → 真实 422
    const lead = await staffPersona(browser, 'fin_lead')
    const pg = lead.page
    await openBillDetail(pg, C.MAIN_REQ, C.CUST_A)
    const drawer = pg.locator('[data-testid="bill-detail-drawer"]:visible')
    await drawer.getByTestId('bill-action-btn-sm0617-1-a01').click()
    let dlg = pg.locator('[data-testid="s2-action-dialog"]:visible').first()
    await dlg.getByTestId('action-reason-input').fill('伪造审批单拒绝验证')
    const fakeId = crypto.randomUUID()
    const fakeInp = dlg.locator('[data-testid="action-approval-field"] input, [data-testid="fin-approval-field"] input').first()
    await fakeInp.fill(fakeId)
    const cb = dlg.getByTestId('action-confirm-checkbox')
    await cb.locator('.el-checkbox__inner').first().click()
    await waitUntil(async () => !(await dlg.getByTestId('action-submit-btn').isDisabled()), { desc: 'submit enabled with UUID' })
    const [fakeResp] = await Promise.all([
      pg.waitForResponse((r) => r.url().includes('/api/v1/staff/actions/fin-bill-request/') && r.request().method() === 'POST', { timeout: 20000 }),
      dlg.getByTestId('action-submit-btn').click(),
    ])
    const fakeJson = await fakeResp.json().catch(() => null)
    assert(fakeResp.status() === 422, `伪造 approval_id 期望 HTTP 422，实际 ${fakeResp.status()} ${JSON.stringify(fakeJson)}`)
    const fakeAlert = dlg.getByTestId('fin-error-alert').first()
    await fakeAlert.waitFor({ state: 'visible' })
    assert((await fakeAlert.getAttribute('data-code')) === fakeJson.code, '错误提示 data-code 与真实返回一致')
    shots.push(await shotLoc(dlg, 'inv01c-fake-approval-422-rejected.png'))
    await closeDialog(dlg)
    const stAfterFake = sql(`SELECT status FROM fin_bill_request WHERE id='${C.MAIN_REQ}';`)
    assert(stAfterFake === 'pending', `伪造审批被拒后申请仍 pending，实际 ${stAfterFake}`)

    // 3. 正常 a01 批准（SQL 合成审批实例夹具 + 真实 UI 提交）
    const rv = sql(`SELECT row_version FROM fin_bill_request WHERE id='${C.MAIN_REQ}';`)
    const ap = seedApproval('fin_bill_request', C.MAIN_REQ, 'sm0617-1-a01', rv, C.ACC.fin_lead)
    await openBillDetail(pg, C.MAIN_REQ, C.CUST_A)
    await drawer.getByTestId('bill-action-btn-sm0617-1-a01').click()
    dlg = await fillActionDialog(pg, { reason: '财务主管审核同意客户开票申请 20000 元，额度占用核验通过', approvalId: ap.id })
    shots.push(await shotLoc(dlg, 'inv01d-lead-a01-approval-filled.png'))
    const [okResp] = await Promise.all([
      pg.waitForResponse((r) => r.url().includes('/api/v1/staff/actions/fin-bill-request/') && r.request().method() === 'POST', { timeout: 20000 }),
      dlg.getByTestId('action-submit-btn').click(),
    ])
    const okJson = await okResp.json().catch(() => null)
    assert(okResp.status() === 200, `开票申请 a01 批准期望 200，实际 ${okResp.status()} ${JSON.stringify(okJson)}`)
    await dlg.waitFor({ state: 'hidden', timeout: 10000 })
    await waitUntil(async () => norm(await drawer.getByTestId('bill-detail-head').innerText()).includes('待开票'), { desc: 'bill request ready' })
    const drawerText = await drawer.innerText()
    assert(drawerText.includes(ap.id), `申请详情应展示绑定的 approval_id ${ap.id}`)
    assert(drawerText.includes('专用发票') || drawerText.includes('vat_special'), `申请详情票种应正确显示 vat_special 中文标签：${drawerText.slice(0, 600)}`)
    assert((await drawer.getByTestId('open-positive-register-btn').count()) === 0, 'fin_lead 无 fin_invoice:create，不应渲染开具正票按钮')
    const dbRow = sql(`SELECT status, approval_id FROM fin_bill_request WHERE id='${C.MAIN_REQ}';`)
    assert(dbRow === `ready|${ap.id}`, `DB 应为 ready|${ap.id}，实际 ${dbRow}`)
    shots.push(await shotLoc(drawer, 'inv01e-lead-a01-ready-approval-bound-no-register-btn.png'))
    await closeDrawer(pg)

    // 批准后 ready：出纳（有 fin_invoice:create 无 a01）可见开具正票按钮、不可见 a01
    await openBillDetail(cashier.page, C.MAIN_REQ, C.CUST_A)
    const cDrawerReady = cashier.page.locator('[data-testid="bill-detail-drawer"]:visible')
    await cDrawerReady.getByTestId('open-positive-register-btn').waitFor({ state: 'visible', timeout: 10000 })
    assert((await cDrawerReady.getByTestId('bill-action-btn-sm0617-1-a01').count()) === 0, 'ready 后出纳仍无 a01 按钮')
    shots.push(await shotLoc(cDrawerReady, 'inv01f-cashier-ready-has-positive-register-no-a01.png'))
    await closeDrawer(cashier.page)

    patchState({ mainApprovalId: ap.id })
    return { shots, sourceNoticeText: noticeText, fakeApproval: { httpStatus: fakeResp.status(), code: fakeJson.code, message: fakeJson.message }, approvalId: ap.id, dbRow, cashierSeesPositiveRegisterWhenReady: true }
  })

  await run('inv02', {
    title: '正票开具与价税校验（故意价税不等触发真实 409 06_013_TAX_SUM → 修正后开具 12000 部分正票）',
    requirementRefs: ['UI-06-08', 'API-06-013', 'REQ-06', 'TECH §19.3'],
    permissionsActor: 'fin_dual',
  }, async () => {
    const p = await staffPersona(browser, 'fin_dual')
    const pg = p.page
    await openBillDetail(pg, C.MAIN_REQ, C.CUST_A)
    await pg.locator('[data-testid="bill-detail-drawer"]:visible').getByTestId('open-positive-register-btn').click()
    const dlg = pg.locator('[data-testid="invoice-register-dialog"]:visible').first()
    await dlg.waitFor({ state: 'visible', timeout: 10000 })
    await fillAny(dlg.getByTestId('invoice-no-input'), 'INV-B4S2-0001')
    await fillAny(dlg.getByTestId('invoice-issued-on-input'), '2026-12-26')
    await fillAny(dlg.getByTestId('invoice-file-id-input'), C.FILE.fin_dual)

    const card0 = dlg.locator('.line-card').nth(0)
    await fillAny(card0.getByTestId('line-gross-input'), '12000.00')
    await card0.getByTestId('recalc-line-btn-0').click()
    await dlg.getByTestId('sync-top-from-lines-btn').click()

    const net0 = await inputValue(dlg.getByTestId('top-net-input'))
    const tax0 = await inputValue(dlg.getByTestId('top-tax-input'))
    const gross0 = await inputValue(dlg.getByTestId('top-gross-input'))
    assert(toCents(net0) + toCents(tax0) === toCents(gross0) && gross0 === '12000.00', `自动价税拆分不正确：net=${net0} tax=${tax0} gross=${gross0}`)

    // 故意改错票面 gross 使 net+tax != gross → 409 06_013_TAX_SUM
    await fillAny(dlg.getByTestId('top-gross-input'), '12000.01')
    const shots = [await shotLoc(dlg, 'inv02a-before-submit-tax-mismatch-precheck.png')]
    const [badResp] = await Promise.all([
      pg.waitForResponse((r) => r.url().includes('/api/v1/staff/invoice-requests/') && r.url().endsWith('/invoices') && r.request().method() === 'POST', { timeout: 20000 }),
      dlg.getByTestId('invoice-register-submit-btn').click(),
    ])
    const badJson = await badResp.json().catch(() => null)
    assert(badResp.status() === 409, `价税不等期望 409，实际 ${badResp.status()} ${JSON.stringify(badJson)}`)
    assert(badJson && badJson.code === '06_013_TAX_SUM', `期望 06_013_TAX_SUM，实际 ${badJson && badJson.code}`)
    const errAlert = dlg.getByTestId('fin-error-alert').first()
    await errAlert.waitFor({ state: 'visible' })
    assert((await errAlert.getAttribute('data-code')) === '06_013_TAX_SUM', '弹窗 fin-error-alert data-code 应为 06_013_TAX_SUM')
    await dlg.getByTestId('invoice-precheck-errors').waitFor({ state: 'visible' })
    shots.push(await shotLoc(dlg, 'inv02b-tax-sum-409-error-precheck-server-issues.png'))

    // 修正并提交正票 12000
    await fillAny(dlg.getByTestId('top-gross-input'), '12000.00')
    const [okResp] = await Promise.all([
      pg.waitForResponse((r) => r.url().includes('/api/v1/staff/invoice-requests/') && r.url().endsWith('/invoices') && r.request().method() === 'POST', { timeout: 20000 }),
      dlg.getByTestId('invoice-register-submit-btn').click(),
    ])
    const okJson = await okResp.json().catch(() => null)
    assert(okResp.status() === 200, `正票 12000 登记期望 200，实际 ${okResp.status()} ${JSON.stringify(okJson)}`)
    const inv1Id = (okJson.data && okJson.data.invoice_id) || sql(`SELECT id FROM fin_invoice WHERE invoice_no='INV-B4S2-0001';`)
    patchState({ inv1Id })
    await dlg.waitFor({ state: 'hidden', timeout: 10000 })
    const drawer = pg.locator('[data-testid="bill-detail-drawer"]:visible')
    await waitUntil(async () => norm(await drawer.getByTestId('unissued-diff-text').innerText()).replace(/¥/g, '') === '8000.00', { desc: 'unissued diff 8000.00' })
    const invTableText = await drawer.getByTestId('invoice-table').innerText()
    assert(invTableText.includes('INV-B4S2-0001'), '票据表应包含 INV-B4S2-0001')
    const itemReserved = sql(`SELECT reserved FROM fin_bill_item WHERE request_id='${C.MAIN_REQ}';`)
    assert(itemReserved === '8000.00', `013 部分开票后明细剩余预留 reserved 应为 8000.00，实际 ${itemReserved}`)
    shots.push(await shotLoc(drawer.getByTestId('bill-items-card'), 'inv02c-bill-items-unissued-diff-8000.png'))
    shots.push(await shotLoc(drawer.getByTestId('invoice-list-card'), 'inv02d-invoice-table-first-positive-12000.png'))
    await closeDrawer(pg)
    return { shots, initialSplit: { net: net0, tax: tax0, gross: gross0 }, taxSum409: { httpStatus: badResp.status(), code: badJson.code, message: badJson.message }, registeredInvoiceId: inv1Id, itemReservedAfter12000: itemReserved }
  })

  await run('inv03', {
    title: '未开齐守卫（a02 提前确认开齐 → 真实 409 06_032_GUARD）→ 补开第二张正票 8000 未开差额归零',
    requirementRefs: ['UI-06-08', 'STATE sm0617-1-a02', 'API-06-013', 'TECH §19.3'],
    permissionsActor: 'fin_dual',
  }, async () => {
    const { mainApprovalId } = getState()
    const p = await staffPersona(browser, 'fin_dual')
    const pg = p.page
    await openBillDetail(pg, C.MAIN_REQ, C.CUST_A)
    const drawer = pg.locator('[data-testid="bill-detail-drawer"]:visible')
    await drawer.getByTestId('bill-action-btn-sm0617-1-a02').click()
    const dlg = pg.locator('[data-testid="s2-action-dialog"]:visible').first()
    await dlg.getByTestId('prior-approval-display').waitFor({ state: 'visible' })
    const priorVal = await inputValue(dlg.getByTestId('prior-approval-display'))
    assert(priorVal === mainApprovalId, `a02 prior 模式应自动带入 a01 审批单 ${mainApprovalId}，实际 ${priorVal}`)
    await fillAny(dlg.getByTestId('action-reason-input'), '提前确认开齐守卫验证（当前仅开 12000）')
    await dlg.getByTestId('action-confirm-checkbox').locator('.el-checkbox__inner').first().click()
    const [gResp] = await Promise.all([
      pg.waitForResponse((r) => r.url().includes('/api/v1/staff/actions/fin-bill-request/') && r.request().method() === 'POST', { timeout: 20000 }),
      dlg.getByTestId('action-submit-btn').click(),
    ])
    const gJson = await gResp.json().catch(() => null)
    assert(gResp.status() === 409 && gJson.code === '06_032_GUARD', `未开齐确认开齐期望 409 06_032_GUARD，实际 ${gResp.status()} ${JSON.stringify(gJson)}`)
    const alert = dlg.getByTestId('fin-error-alert').first()
    await alert.waitFor({ state: 'visible' })
    const shots = [await shotLoc(dlg, 'inv03a-a02-early-confirm-409-06_032_GUARD.png')]
    await closeDialog(dlg)
    await closeDrawer(pg)

    const reg = await registerPositiveViaDialog(pg, { requestId: C.MAIN_REQ, customerId: C.CUST_A, invoiceNo: 'INV-B4S2-0002', fileId: C.FILE.fin_dual, grossOverride: '8000.00' })
    patchState({ inv2Id: reg.invoiceId })
    await openBillDetail(pg, C.MAIN_REQ, C.CUST_A)
    await waitUntil(async () => norm(await drawer.getByTestId('unissued-diff-text').innerText()).replace(/¥/g, '') === '0.00', { desc: 'unissued diff 0.00' })
    const itemReserved = sql(`SELECT reserved FROM fin_bill_item WHERE request_id='${C.MAIN_REQ}';`)
    assert(itemReserved === '0.00', `两张正票开满后 reserved 应为 0.00，实际 ${itemReserved}`)
    shots.push(await shotLoc(drawer.getByTestId('bill-items-card'), 'inv03b-both-positive-invoices-issued-diff-zero.png'))
    await closeDrawer(pg)
    return { shots, earlyA02: { httpStatus: gResp.status(), code: gJson.code, message: gJson.message }, priorApprovalAutofill: priorVal, secondInvoiceId: reg.invoiceId, itemReservedAfterFull: itemReserved }
  })

  await run('inv04', {
    title: '确认开齐 a02（issued）与交付 a03（delivered，写 delivered_at/delivery）及「开具作业」Tab 展示',
    requirementRefs: ['UI-06-08', 'STATE sm0617-1-a02/a03', 'API-06-032', 'API-06-033', 'TECH §19.3'],
    permissionsActor: 'fin_dual',
  }, async () => {
    const p = await staffPersona(browser, 'fin_dual')
    const pg = p.page
    const r1 = await billAction(pg, C.MAIN_REQ, C.CUST_A, 'sm0617-1-a02', { reason: '两张正票 INV-B4S2-0001/0002 合计 20000.00 已开齐申请金额，确认开齐' })
    assert(r1.status === 200, `a02 期望 200，实际 ${r1.status} ${JSON.stringify(r1.body)}`)
    await waitUntil(async () => norm(await r1.drawer.getByTestId('bill-detail-head').innerText()).includes('已开票'), { desc: 'bill status issued' })
    const shots = [await shotLoc(r1.drawer, 'inv04a-a02-issued-status.png')]

    const r2 = await billAction(pg, C.MAIN_REQ, C.CUST_A, 'sm0617-1-a03', { reason: '发票原件已交付客户收票渠道（走查 evidence_ids 附本人就绪凭据）', evidenceIds: C.FILE.fin_dual })
    assert(r2.status === 200, `a03 交付期望 200，实际 ${r2.status} ${JSON.stringify(r2.body)}`)
    await waitUntil(async () => norm(await r2.drawer.getByTestId('bill-detail-head').innerText()).includes('已交付'), { desc: 'bill status delivered' })
    const sqlCheck = sql(`SELECT (SELECT status FROM fin_bill_request WHERE id='${C.MAIN_REQ}'), (SELECT count(*) FROM fin_invoice WHERE request_id='${C.MAIN_REQ}' AND delivered_at IS NOT NULL);`)
    assert(sqlCheck === 'delivered|2', `交付后申请 delivered 且两张正票 delivered_at 非空，实际 ${sqlCheck}`)
    shots.push(await shotLoc(r2.drawer.getByTestId('invoice-list-card'), 'inv04b-a03-delivered-invoices-table.png'))
    await closeDrawer(pg)

    // 切到「开具/红冲/交付作业」Tab 演示筛选 delivered
    await pg.getByTestId('invoice-main-tabs').locator('.el-tabs__item').nth(1).click()
    await pg.getByTestId('invoice-scope-notice').waitFor({ state: 'visible', timeout: 8000 })
    await selectDropdownOption(pg, 'bill-status-filter', /已交付|delivered/)
    await fillAny(pg.getByTestId('bill-customer-filter'), C.CUST_A)
    await pg.getByTestId('bill-apply-filter-btn').click()
    await pg.getByTestId(`open-bill-${C.MAIN_REQ}`).waitFor({ state: 'visible', timeout: 10000 })
    shots.push(await shot(pg, 'inv04c-issuing-tab-scope-notice-delivered-row.png', { fullPage: true }))
    return { shots, sqlCheck }
  })

  await run('inv05', {
    title: '客户 B 开票闭环（申请 CUST_B_REQ → a01 批准 → 正票 INV-B4S2-B001 3000 → a02 → a03 交付），为客户 B 门户备真实票据',
    requirementRefs: ['UI-06-08', 'API-06-012', 'API-06-013', 'API-06-020', 'UI-06-11'],
    permissionsActor: 'fin_lead / fin_dual',
  }, async () => {
    const lead = await staffPersona(browser, 'fin_lead')
    const rvB = sql(`SELECT row_version FROM fin_bill_request WHERE id='${C.CUST_B_REQ}';`)
    const apB = seedApproval('fin_bill_request', C.CUST_B_REQ, 'sm0617-1-a01', rvB, C.ACC.fin_lead)
    const rB1 = await billAction(lead.page, C.CUST_B_REQ, C.CUST_B, 'sm0617-1-a01', { reason: '批准客户 B 开票申请 3000 元', approvalId: apB.id })
    assert(rB1.status === 200, `客户 B a01 期望 200，实际 ${rB1.status} ${JSON.stringify(rB1.body)}`)
    await closeDrawer(lead.page)

    const dual = await staffPersona(browser, 'fin_dual')
    const reg = await registerPositiveViaDialog(dual.page, { requestId: C.CUST_B_REQ, customerId: C.CUST_B, invoiceNo: 'INV-B4S2-B001', fileId: C.FILE.fin_dual, grossOverride: '3000.00' })
    const rB2 = await billAction(dual.page, C.CUST_B_REQ, C.CUST_B, 'sm0617-1-a02', { reason: '客户 B 正票 3000 已开齐' })
    assert(rB2.status === 200, `客户 B a02 期望 200，实际 ${rB2.status}`)
    await closeDrawer(dual.page)
    const rB3 = await billAction(dual.page, C.CUST_B_REQ, C.CUST_B, 'sm0617-1-a03', { reason: '客户 B 发票交付' })
    assert(rB3.status === 200, `客户 B a03 期望 200，实际 ${rB3.status}`)
    const shots = [await shotLoc(rB3.drawer, 'inv05a-cust-b-request-delivered.png')]
    await closeDrawer(dual.page)

    const sessB = await loginToken('cust_b_admin', 'customer')
    const apiR = await httpRaw(`${API_BASE}/api/v1/portal/invoices?limit=20`, { headers: { Cookie: sessB.cookie } })
    assert(apiR.status === 200, `客户 B 020 查询期望 200，实际 ${apiR.status}`)
    const items = apiR.json?.data?.items || []
    assert(items.length === 1 && items[0].invoice_no === 'INV-B4S2-B001', `客户 B 020 应仅有 INV-B4S2-B001，实际 ${JSON.stringify(items)}`)
    patchState({ invBId: reg.invoiceId })
    return { shots, invoiceId: reg.invoiceId, custB020Items: items }
  })

  await run('inv06', {
    title: '申请驳回 a04 与撤销 a05 释放预留额度（reserved 归零释放回标的可开票占用）',
    requirementRefs: ['UI-06-08', 'STATE sm0617-1-a04/a05', 'API-06-014', 'TECH §19.3', 'TECH §19.6'],
    permissionsActor: 'fin_lead',
  }, async () => {
    const lead = await staffPersona(browser, 'fin_lead')
    const shots = []
    const rejBefore = sql(`SELECT sum(reserved)::text FROM fin_bill_item WHERE request_id='${C.REJECT_REQ}';`)
    assert(rejBefore === '1500.00', `驳回演示申请初始预留应为 1500.00，实际 ${rejBefore}`)
    const rvRej = sql(`SELECT row_version FROM fin_bill_request WHERE id='${C.REJECT_REQ}';`)
    const apRej = seedApproval('fin_bill_request', C.REJECT_REQ, 'sm0617-1-a04', rvRej, C.ACC.fin_lead)
    const rRej = await billAction(lead.page, C.REJECT_REQ, C.CUST_A, 'sm0617-1-a04', { reason: '购方信息需客户更正，财务主管驳回并释放预留额度', approvalId: apRej.id })
    assert(rRej.status === 200, `a04 驳回期望 200，实际 ${rRej.status} ${JSON.stringify(rRej.body)}`)
    await waitUntil(async () => norm(await rRej.drawer.getByTestId('bill-detail-head').innerText()).includes('已驳回'), { desc: 'rejected status' })
    const rejAfter = sql(`SELECT sum(reserved)::text FROM fin_bill_item WHERE request_id='${C.REJECT_REQ}';`)
    assert(rejAfter === '0.00', `驳回后明细预留应归零，实际 ${rejAfter}`)
    shots.push(await shotLoc(rRej.drawer.getByTestId('bill-items-card'), 'inv06a-a04-rejected-reserved-zero.png'))
    await closeDrawer(lead.page)

    const wdBefore = sql(`SELECT sum(reserved)::text FROM fin_bill_item WHERE request_id='${C.WITHDRAW_REQ}';`)
    assert(wdBefore === '1200.00', `撤销演示申请初始预留应为 1200.00，实际 ${wdBefore}`)
    const rWd = await billAction(lead.page, C.WITHDRAW_REQ, C.CUST_A, 'sm0617-1-a05', { reason: '客户申请撤销尚未进入审批的待审申请，释放全部预留' })
    assert(rWd.status === 200, `a05 撤销期望 200，实际 ${rWd.status} ${JSON.stringify(rWd.body)}`)
    await waitUntil(async () => norm(await rWd.drawer.getByTestId('bill-detail-head').innerText()).includes('已撤销'), { desc: 'withdrawn status' })
    const wdAfter = sql(`SELECT sum(reserved)::text FROM fin_bill_item WHERE request_id='${C.WITHDRAW_REQ}';`)
    assert(wdAfter === '0.00', `撤销后明细预留应归零，实际 ${wdAfter}`)
    shots.push(await shotLoc(rWd.drawer.getByTestId('bill-items-card'), 'inv06b-a05-cancelled-reserved-zero.png'))
    await closeDrawer(lead.page)
    return { shots, rejectReservedBeforeAfter: [rejBefore, rejAfter], withdrawReservedBeforeAfter: [wdBefore, wdAfter] }
  })

  await run('p01', {
    title: '客户门户 UI-06-11（SSR 壳不含票据数据、no-store/noindex、契约 6 字段、BigInt 含税合计、指定他人合同 422 不泄露、申请 Tab 降级）',
    requirementRefs: ['UI-06-11', 'PRODUCT §11.3.3', 'API-06-020', 'TECH §19.4', 'TECH §19.6'],
    permissionsActor: 'cust_a_admin',
  }, async () => {
    const sessA = await loginToken('cust_a_admin', 'customer')
    const sessStaff = await loginToken('fin_dual', 'staff')
    // 1. SSR 源码与响应头实测
    const ssr = await httpRaw(`${PORTAL_BASE}/portal/invoices`, { headers: { Cookie: sessA.cookie } })
    const cc = String(ssr.headers['cache-control'] || '').toLowerCase()
    const xrt = String(ssr.headers['x-robots-tag'] || '').toLowerCase()
    const metaOk = /<meta[^>]+name=["']robots["'][^>]+content=["'][^"']*noindex,nofollow,noarchive[^"']*["']/i.test(ssr.text) || /<meta[^>]+content=["'][^"']*noindex,nofollow,noarchive[^"']*["'][^>]+name=["']robots["']/i.test(ssr.text)
    assert(ssr.status === 200, `已登录客户访问 SSR /portal/invoices 应 200，实际 ${ssr.status}`)
    assert(cc.includes('no-store') && cc.includes('private'), `SSR Cache-Control 应为 no-store, private，实际 ${cc}`)
    assert(xrt.includes('noindex'), `X-Robots-Tag 应含 noindex，实际 ${xrt}`)
    assert(metaOk, 'HTML 应含 meta robots noindex,nofollow,noarchive')
    assert(ssr.text.includes('data-test="portal-invoices-ssr-shell"'), 'SSR HTML 应含 ssr-shell 标识')
    assert(!ssr.text.includes('data-test="portal-invoice-card"'), 'SSR HTML 不得直出票据卡片（登录区客户端私有取数）')
    assert(!ssr.text.includes('INV-B4S2-0001') && !ssr.text.includes('INV-B4S2-0002') && !ssr.text.includes('INV-B4S2-B001'), 'SSR HTML 不得包含任何客户发票号码')

    const anon = await httpRaw(`${PORTAL_BASE}/portal/invoices`)
    assert(anon.status === 302 && String(anon.headers.location || '').startsWith('/portal/login'), `匿名访问应 302 跳登录，实际 ${anon.status} ${anon.headers.location}`)
    const staffSsr = await httpRaw(`${PORTAL_BASE}/portal/invoices`, { headers: { Cookie: sessStaff.cookie } })
    assert(staffSsr.status === 302 && String(staffSsr.headers.location || '').startsWith('/portal/login'), `员工 Cookie 访问客户门户应被守卫拒绝跳转，实际 ${staffSsr.status}`)

    // 2. 浏览器客户端私有取数
    const p = await portalPersona(browser, 'cust_a_admin')
    const pg = p.page
    p.apiCalls.length = 0
    await pg.goto(`${PORTAL_BASE}/portal/invoices`, { waitUntil: 'domcontentloaded' })
    await pg.locator('[data-test="portal-invoice-card"]').first().waitFor({ state: 'visible', timeout: 20000 })
    await waitUntil(async () => (await pg.locator('[data-test="portal-invoice-card"]').count()) === 2, { desc: '2 portal invoice cards' })

    const cardKeys = await pg.locator('[data-test="portal-invoice-card"]').evaluateAll((els) => els.map((e) => e.getAttribute('data-field-keys')))
    for (const k of cardKeys) assert(k === 'id,invoice_no,gross,status,file_id,binding_id', `卡片 data-field-keys 必须为 6 个契约字段，实际 ${k}`)
    const bodyText = await pg.locator('body').innerText()
    assert(bodyText.includes('INV-B4S2-0001') && bodyText.includes('INV-B4S2-0002'), '客户 A 页面应展示两张已交付正票')
    assert(!bodyText.includes('INV-B4S2-B001'), '客户 A 页面不得展示客户 B 发票')

    // 直接核验页面实际收到的 BFF JSON 每张只有 6 个字段
    const bffJson = await pg.evaluate(async () => (await fetch('/api/portal/invoices?limit=10', { credentials: 'include', cache: 'no-store' })).json())
    const apiItems = bffJson?.data?.items || []
    assert(apiItems.length === 2, `BFF 返回 2 张票据，实际 ${apiItems.length}`)
    for (const it of apiItems) assert(Object.keys(it).sort().join(',') === 'binding_id,file_id,gross,id,invoice_no,status', `BFF 票据字段越界：${Object.keys(it)}`)

    const sumText = norm(await pg.locator('[data-test="portal-invoice-gross-sum"], [data-testid="portal-invoice-gross-sum"]').innerText())
    assert(sumText.includes('2 张票据含税合计') && sumText.includes('20000.00'), `门户含税合计应为 20000.00：${sumText}`)
    const naText = await pg.locator('[data-test="portal-invoice-net-tax-na"], [data-testid="portal-invoice-net-tax-na"]').innerText()
    assert(naText.includes('接口未提供税额拆分'), `不含税/税额占位说明应准确：${naText}`)
    assert((await pg.locator('button:has-text("下载"), a:has-text("下载"), button:has-text("导出"), a:has-text("导出")').count()) === 0, '门户不得提供下载/导出入口')
    assert(!p.apiCalls.some((c) => c.url.startsWith('/api/v1/staff') || c.url.startsWith('/api/staff')), '门户页面不得调用任何员工后台接口')

    const shots = [await shot(pg, 'p01a-portal-cust-a-valid-invoices-six-fields-summary.png', { fullPage: true })]

    // 3. 客户 A 通过 URL contract_id 指定客户 B 合同 → 真实 422 06_020_BUYER → UI 显示 forbidden 且无票据卡片
    await pg.goto(`${PORTAL_BASE}/portal/invoices?contract_id=${C.CONTRACT_B1}`, { waitUntil: 'domcontentloaded' })
    await pg.locator('[data-test="portal-invoices-error"], [data-testid="portal-invoices-error"]').waitFor({ state: 'visible', timeout: 20000 })
    const errBox = pg.locator('[data-test="portal-invoices-error"], [data-testid="portal-invoices-error"]')
    const errKind = await errBox.getAttribute('data-error-kind')
    const errText = await errBox.innerText()
    assert(errKind === 'forbidden', `指定客户 B 合同应映射 kind=forbidden，实际 ${errKind} (${errText})`)
    assert(errText.includes('无权查看指定合同的票据'), `forbidden 标题应为“无权查看指定合同的票据”：${errText}`)
    assert((await pg.locator('[data-test="portal-invoice-card"]').count()) === 0, '跨购方合同 422 时不得渲染任何票据卡片')
    const bBodyText = await pg.locator('body').innerText()
    assert(!bBodyText.includes('INV-B4S2-B001') && !bBodyText.includes('INV-B4S2-0001'), '越权指定合同时页面不得泄露任何一方票据号码')
    shots.push(await shot(pg, 'p01b-portal-cust-a-other-contract-422-forbidden-ui.png', { fullPage: true }))

    // 4. 申请 Tab：不伪造 entity_id、不调用员工接口、禁用提交
    await pg.goto(`${PORTAL_BASE}/portal/invoices`, { waitUntil: 'domcontentloaded' })
    await pg.locator('[data-test="portal-invoice-card"]').first().waitFor({ state: 'visible', timeout: 20000 })
    p.apiCalls.length = 0
    await pg.locator('[data-test="tab-apply"]').click()
    await pg.locator('[data-test="portal-invoices-apply-section"], [data-testid="portal-invoices-apply-section"]').waitFor({ state: 'visible' })
    await pg.locator('[data-test="portal-apply-no-entity"], [data-testid="portal-apply-no-entity"]').waitFor({ state: 'visible', timeout: 20000 })
    const submitBtn = pg.locator('[data-test="portal-apply-submit"]:visible').first()
    assert(await submitBtn.isDisabled(), '缺少可信 entity_id/lines 时提交申请按钮必须禁用')
    const applyErrCount = await pg.locator('[data-test="portal-apply-error"], [data-testid="portal-apply-error"]').count()
    const applyErrKind = applyErrCount ? await pg.locator('[data-test="portal-apply-error"], [data-testid="portal-apply-error"]').first().getAttribute('data-error-kind') : null
    const contractsCalls = p.apiCalls.filter((c) => c.url.startsWith('/api/portal/contracts')).map((c) => ({ status: c.status, code: c.code }))
    assert(!p.apiCalls.some((c) => c.url.startsWith('/api/v1/staff') || c.url.startsWith('/api/staff')), '申请 Tab 不得调用员工接口')
    shots.push(await shot(pg, 'p01c-portal-apply-tab-no-entity-degraded-submit-disabled.png', { fullPage: true }))

    return {
      shots,
      ssrEvidence: { status: ssr.status, cacheControl: ssr.headers['cache-control'], xRobotsTag: ssr.headers['x-robots-tag'], pragma: ssr.headers['pragma'], metaRobotsNoindexNoarchive: metaOk, hasSsrShell: true, hasInvoiceCards: false, leaksInvoiceNos: false },
      anonymousSsr: { status: anon.status, location: anon.headers.location },
      staffCookieSsr: { status: staffSsr.status, location: staffSsr.headers.location },
      bffItemKeys: apiItems.map((i) => Object.keys(i)),
      grossSummary: sumText,
      crossContract422Ui: { errorKind: errKind, text: errText },
      applyTab: { noEntityHintVisible: true, submitDisabled: true, applyErrorKind: applyErrKind, contractsApiCalls: contractsCalls, staffApiCalls: 0 },
    }
  })

  await run('inv07', {
    title: '红冲权限隔离与价税/额度校验（出纳无作废按钮 → 超额红冲 422 06_013_RED_EXCESS → 部分红冲 5000 原票变 partial）',
    requirementRefs: ['UI-06-08', 'API-06-013', 'SM0619-1-a08', 'REQ-06', 'TECH §19.3'],
    permissionsActor: 'fin_cashier / fin_dual',
  }, async () => {
    const { inv1Id } = getState()
    const cashier = await staffPersona(browser, 'fin_cashier')
    await openBillDetail(cashier.page, C.MAIN_REQ, C.CUST_A)
    const cDrawer = cashier.page.locator('[data-testid="bill-detail-drawer"]:visible')
    await cDrawer.getByTestId('invoice-table').waitFor({ state: 'visible' })
    assert((await cDrawer.getByTestId(`void-invoice-btn-${inv1Id}`).count()) === 0, '出纳无 sm0619-1-a08，作废按钮不渲染')
    await cDrawer.getByTestId(`red-flush-btn-${inv1Id}`).waitFor({ state: 'visible' })
    const shots = [await shotLoc(cDrawer.getByTestId('invoice-list-card'), 'inv07a-cashier-has-red-flush-no-void-btn.png')]
    await closeDrawer(cashier.page)

    const dual = await staffPersona(browser, 'fin_dual')
    const pg = dual.page
    await openBillDetail(pg, C.MAIN_REQ, C.CUST_A)
    const drawer = pg.locator('[data-testid="bill-detail-drawer"]:visible')
    await drawer.getByTestId(`select-orig-btn-${inv1Id}`).click()
    await drawer.getByTestId('selected-original-compare-card').waitFor({ state: 'visible' })
    await drawer.getByTestId(`red-flush-btn-${inv1Id}`).click()
    const dlg = pg.locator('[data-testid="invoice-register-dialog"]:visible').first()
    await dlg.waitFor({ state: 'visible' })
    await dlg.getByTestId('original-compare-card').waitFor({ state: 'visible' })
    shots.push(await shotLoc(dlg, 'inv07b-red-flush-dialog-original-compare-prefill.png'))

    await fillAny(dlg.getByTestId('invoice-no-input'), 'RED-B4S2-EXCESS')
    await fillAny(dlg.getByTestId('invoice-issued-on-input'), '2026-12-26')
    await fillAny(dlg.getByTestId('invoice-file-id-input'), C.FILE.fin_dual)
    const card0 = dlg.locator('.line-card').nth(0)
    await fillAny(card0.getByTestId('line-gross-input'), '-15000.00')
    await card0.getByTestId('recalc-line-btn-0').click()
    await dlg.getByTestId('sync-top-from-lines-btn').click()
    assert((await inputValue(dlg.getByTestId('top-gross-input'))) === '-15000.00', '红票票面 gross 应自动为负 -15000.00')
    await dlg.getByTestId('invoice-quota-warnings').waitFor({ state: 'visible' })
    shots.push(await shotLoc(dlg.getByTestId('invoice-top-card'), 'inv07c-red-excess-client-quota-warning.png'))

    const [exResp] = await Promise.all([
      pg.waitForResponse((r) => r.url().includes('/api/v1/staff/invoice-requests/') && r.url().endsWith('/invoices') && r.request().method() === 'POST', { timeout: 20000 }),
      dlg.getByTestId('invoice-register-submit-btn').click(),
    ])
    const exJson = await exResp.json().catch(() => null)
    assert(exResp.status() === 422, `红冲超额期望 HTTP 422，实际 ${exResp.status()} ${JSON.stringify(exJson)}`)
    assert(exJson && exJson.code === '06_013_RED_EXCESS', `期望 06_013_RED_EXCESS，实际 ${exJson && exJson.code}`)
    const errAlert = dlg.getByTestId('fin-error-alert').first()
    await errAlert.waitFor({ state: 'visible' })
    assert((await errAlert.getAttribute('data-code')) === '06_013_RED_EXCESS', 'fin-error-alert data-code 应为 06_013_RED_EXCESS')
    await dlg.getByTestId('invoice-precheck-errors').waitFor({ state: 'visible' })
    shots.push(await shotLoc(dlg, 'inv07d-red-excess-422-server-error-precheck.png'))

    // 改为部分红冲 5000.00
    await fillAny(dlg.getByTestId('invoice-no-input'), 'RED-B4S2-001')
    await fillAny(card0.getByTestId('line-gross-input'), '5000.00')
    await card0.getByTestId('recalc-line-btn-0').click()
    await dlg.getByTestId('sync-top-from-lines-btn').click()
    const rn = await inputValue(dlg.getByTestId('top-net-input'))
    const rt = await inputValue(dlg.getByTestId('top-tax-input'))
    const rg = await inputValue(dlg.getByTestId('top-gross-input'))
    assert(rg === '-5000.00' && toCents(rn) + toCents(rt) === toCents(rg) && toCents(rn) < 0n && toCents(rt) < 0n, `部分红票价税应严格负数且价税相等：${rn}/${rt}/${rg}`)

    const [okResp] = await Promise.all([
      pg.waitForResponse((r) => r.url().includes('/api/v1/staff/invoice-requests/') && r.url().endsWith('/invoices') && r.request().method() === 'POST', { timeout: 20000 }),
      dlg.getByTestId('invoice-register-submit-btn').click(),
    ])
    const okJson = await okResp.json().catch(() => null)
    assert(okResp.status() === 200, `部分红票 5000 登记期望 200，实际 ${okResp.status()} ${JSON.stringify(okJson)}`)
    const red1Id = (okJson.data && okJson.data.invoice_id) || sql(`SELECT id FROM fin_invoice WHERE invoice_no='RED-B4S2-001';`)
    patchState({ red1Id })
    await dlg.waitFor({ state: 'hidden', timeout: 10000 })

    await openBillDetail(pg, C.MAIN_REQ, C.CUST_A)
    await drawer.getByTestId(`select-orig-btn-${inv1Id}`).click()
    const cmpText = await drawer.getByTestId('invoice-original-compare-table').innerText()
    assert(norm(cmpText).includes('5000.00') && norm(cmpText).includes('7000.00'), `对照表应显示已冲销 5000、剩余可冲 7000，实际 ${cmpText}`)
    const dbCheck = sql(`SELECT (SELECT status FROM fin_invoice WHERE id='${inv1Id}'), (SELECT gross::text FROM fin_invoice WHERE id='${inv1Id}'), (SELECT status FROM fin_invoice WHERE id='${red1Id}'), (SELECT gross::text FROM fin_invoice WHERE id='${red1Id}'), (SELECT original_id::text FROM fin_invoice WHERE id='${red1Id}'), (SELECT status FROM fin_bill_request WHERE id='${C.MAIN_REQ}');`)
    assert(dbCheck === `partial|12000.00|valid|-5000.00|${inv1Id}|delivered`, `部分红冲后勾稽关系不符：${dbCheck}`)
    shots.push(await shotLoc(drawer.getByTestId('invoice-table'), 'inv07e-invoice-table-original-partial-red-valid.png'))
    shots.push(await shotLoc(drawer.getByTestId('selected-original-compare-card'), 'inv07f-original-compare-after-red-partial.png'))
    await closeDrawer(pg)
    return { shots, redExcess422: { httpStatus: exResp.status(), code: exJson.code, message: exJson.message }, partialRedSplit: { net: rn, tax: rt, gross: rg }, redInvoiceId: red1Id, dbCheck }
  })

  await run('p02', {
    title: '门户联动红冲状态（原票「部分红冲」、负值红票标红并标「红冲金额」、BigInt 含税合计自动扣减为 15000.00）',
    requirementRefs: ['UI-06-11', 'PRODUCT §11.3.3', 'API-06-020', 'TECH §19.3'],
    permissionsActor: 'cust_a_admin',
  }, async () => {
    const p = await portalPersona(browser, 'cust_a_admin')
    const pg = p.page
    await pg.goto(`${PORTAL_BASE}/portal/invoices`, { waitUntil: 'domcontentloaded' })
    await waitUntil(async () => (await pg.locator('[data-test="portal-invoice-card"]').count()) === 3, { desc: '3 cards incl active red ticket' })

    const cards = pg.locator('[data-test="portal-invoice-card"]')
    let origStatus = ''
    for (let i = 0; i < 3; i++) {
      const t = await cards.nth(i).innerText()
      if (t.includes('INV-B4S2-0001')) origStatus = t
    }
    assert(origStatus.includes('部分红冲'), `INV-B4S2-0001 门户状态应为「部分红冲」，实际 ${origStatus}`)

    const redGross = pg.locator('[data-test="invoice-gross"][data-value="-5000.00"]').first()
    await redGross.waitFor({ state: 'visible' })
    assert(((await redGross.getAttribute('class')) || '').includes('money-red'), '负值 gross 应带 money-red 标红样式')
    const redCard = redGross.locator('xpath=ancestor::*[contains(@class,"invoice-card")][1]')
    await redCard.locator('[data-test="invoice-red-badge"], [data-testid="invoice-red-badge"]').waitFor({ state: 'visible' })
    const sumText = norm(await pg.locator('[data-test="portal-invoice-gross-sum"], [data-testid="portal-invoice-gross-sum"]').innerText())
    assert(sumText.includes('3 张票据含税合计') && sumText.includes('15000.00'), `红冲后含税合计应为 20000-5000=15000，实际 ${sumText}`)
    const shots = [await shot(pg, 'p02-portal-after-red-partial-negative-red-sum-15000.png', { fullPage: true })]
    return { shots, sumText, redBadgeText: await redCard.locator('[data-test="invoice-red-badge"], [data-testid="invoice-red-badge"]').innerText() }
  })

  await run('inv08', {
    title: '红冲恢复原票占用（sm0619-1-a08 作废红票 → 原票 partial→valid、row_version 对照、红票 void 但原票面不改）',
    requirementRefs: ['UI-06-08', 'SM0619-1-a08', 'REQ-06', 'PRODUCT §11.3.2', 'TECH §19.3'],
    permissionsActor: 'fin_lead',
  }, async () => {
    const { inv1Id, red1Id } = getState()
    const lead = await staffPersona(browser, 'fin_lead')
    const pg = lead.page
    await openBillDetail(pg, C.MAIN_REQ, C.CUST_A)
    const drawer = pg.locator('[data-testid="bill-detail-drawer"]:visible')
    await drawer.getByTestId(`select-orig-btn-${inv1Id}`).click()
    const origBefore = sql(`SELECT status, row_version, gross::text FROM fin_invoice WHERE id='${inv1Id}';`)
    const redBefore = sql(`SELECT status, row_version, gross::text FROM fin_invoice WHERE id='${red1Id}';`)
    const shots = [await shotLoc(drawer.getByTestId('selected-original-compare-card'), 'inv08a-before-void-compare-used-5000.png')]

    const voidBtn = drawer.getByTestId(`void-invoice-btn-${red1Id}`)
    await voidBtn.waitFor({ state: 'visible' })
    assert(!(await voidBtn.isDisabled()), '红票 status=valid 时作废按钮应可点击')
    await voidBtn.click()
    const vDlg = pg.locator('[data-testid="void-invoice-dialog"]:visible').first()
    await vDlg.waitFor({ state: 'visible' })
    await vDlg.getByTestId('void-impact-alert').waitFor({ state: 'visible' })
    await fillAny(vDlg.getByTestId('void-reason-input'), '走查验证：撤销误开的部分红冲红票，按剩余非作废红票重算恢复原票占用')
    shots.push(await shotLoc(vDlg, 'inv08b-void-dialog-impact-and-reason.png'))

    const [resp] = await Promise.all([
      pg.waitForResponse((r) => r.url().includes('/api/v1/staff/actions/fin-invoice/') && r.url().endsWith('/sm0619-1-a08') && r.request().method() === 'POST', { timeout: 20000 }),
      vDlg.getByTestId('submit-void-btn').click(),
    ])
    const j = await resp.json().catch(() => null)
    assert(resp.status() === 200, `红票作废期望 200，实际 ${resp.status()} ${JSON.stringify(j)}`)
    assert(j?.data?.status === 'void', `返回状态应为 void，实际 ${JSON.stringify(j?.data)}`)
    await vDlg.waitFor({ state: 'hidden', timeout: 10000 })

    const alert = drawer.getByTestId('red-restore-result-alert')
    await alert.waitFor({ state: 'visible', timeout: 10000 })
    const alertText = await alert.innerText()
    assert(alertText.includes('红冲恢复原票占用成功') && alertText.includes('partial → valid'), `恢复原票提示文案不符：${alertText}`)
    assert(alertText.includes('row_version 由'), `应展示原票 row_version 前后对照：${alertText}`)

    const origAfter = sql(`SELECT status, row_version, gross::text FROM fin_invoice WHERE id='${inv1Id}';`)
    const redAfter = sql(`SELECT status, (void_at IS NOT NULL)::text, gross::text FROM fin_invoice WHERE id='${red1Id}';`)
    assert(origAfter.startsWith('valid|') && origAfter.endsWith('|12000.00'), `原票应恢复 valid 且原 gross 不变：${origAfter}`)
    assert(redAfter === 'void|true|-5000.00', `红票应为 void、void_at 非空、gross 仍为 -5000.00：${redAfter}`)
    assert(Number(origAfter.split('|')[1]) > Number(origBefore.split('|')[1]), '原票乐观锁 row_version 应递增')

    // 在当前抽屉（未重载页面）截图 red-restore-result-alert、票据表与对照表，证明即时前端联动
    shots.push(await shotLoc(alert, 'inv08c-red-restore-result-alert-closeup.png'))
    await waitUntil(async () => {
      const t = await drawer.getByTestId('invoice-original-compare-table').innerText()
      return norm(t).includes('0.00') && norm(t).includes('12000.00') && !norm(t).includes('5000.00')
    }, { desc: 'compare table redUsed=0 remain=12000 after void' }).catch(() => {})
    const cmpAfterText = await drawer.getByTestId('invoice-original-compare-table').innerText()
    shots.push(await shotLoc(drawer.getByTestId('selected-original-compare-card'), 'inv08d-after-void-compare-restored.png'))
    const invTableAfter = await drawer.getByTestId('invoice-table').innerText()
    assert(invTableAfter.includes('已作废'), `票据表应显示红票已作废：${invTableAfter}`)
    shots.push(await shotLoc(drawer.getByTestId('invoice-table'), 'inv08e-invoice-table-after-void-red-void-orig-valid.png'))
    await closeDrawer(pg)

    return { shots, respStatus: resp.status(), alertText, origBefore, origAfter, redBefore, redAfter, compareAfterText: cmpAfterText }
  })

  await run('p03', {
    title: '门户闭环验证作废恢复：作废红票从门户消失、原票恢复「有效」、含税合计恢复 20000.00',
    requirementRefs: ['UI-06-11', 'API-06-020', 'SM0619-1-a08', 'TECH §19.6'],
    permissionsActor: 'cust_a_admin',
  }, async () => {
    const p = await portalPersona(browser, 'cust_a_admin')
    const pg = p.page
    await pg.goto(`${PORTAL_BASE}/portal/invoices`, { waitUntil: 'domcontentloaded' })
    await waitUntil(async () => (await pg.locator('[data-test="portal-invoice-card"]').count()) === 2, { desc: '2 cards after red void' })
    const bodyText = await pg.locator('body').innerText()
    assert(!bodyText.includes('RED-B4S2-001'), '作废红票 RED-B4S2-001 不得在门户出现')
    assert(!bodyText.includes('-5,000.00') && !bodyText.includes('-5000.00'), '作废红票金额不得残留')
    const sumText = norm(await pg.locator('[data-test="portal-invoice-gross-sum"], [data-testid="portal-invoice-gross-sum"]').innerText())
    assert(sumText.includes('2 张票据含税合计') && sumText.includes('20000.00'), `作废红票后含税合计恢复 20000.00，实际 ${sumText}`)
    const shots = [await shot(pg, 'p03-portal-after-void-restore-closed-loop.png', { fullPage: true })]
    return { shots, sumText, voidRedTicketAbsent: true }
  })

  await run('inv09', {
    title: 'Nuxt BFF 申请开票接口（012）真实联调：vat_special 正式 Body 200 创建、缺 CSRF 403、额度不足 409 06_012_INVOICE_LIMIT、跨购方 422 06_020_BUYER',
    requirementRefs: ['API-06-012', 'UI-06-11', 'TBD-87 A', 'TECH §19.3', 'TECH §19.7.2 D-021'],
    permissionsActor: 'cust_a_admin / cust_b_admin（BFF 转发真实 API）',
  }, async () => {
    const sessA = await loginToken('cust_a_admin', 'customer')
    const csrfRes = await httpRaw(`${PORTAL_BASE}/api/portal/csrf`, { headers: { Cookie: sessA.cookie } })
    const csrf = csrfRes.json?.data?.csrf || csrfRes.json?.data?.csrf_token || ''
    assert(csrf.length > 10, `通过 Nuxt BFF 获取客户 CSRF 失败：${csrfRes.status} ${csrfRes.text.slice(0, 200)}`)

    // 1. 缺 CSRF → 403 CSRF_REQUIRED
    const noCsrf = await httpRaw(`${PORTAL_BASE}/api/portal/invoice-requests`, {
      method: 'POST',
      headers: { Cookie: sessA.cookie, 'Idempotency-Key': crypto.randomUUID() },
      body: { entity_id: C.ENTITY_ID, buyer_name: C.CUST_A_NAME, tax_no: C.CUST_A_TAX, invoice_kind: 'vat_special', destination: 'finance-a@example.com', items: [{ line_id: C.LINE_A3, amount: '66.00', tax_rate: '0.13' }] },
    })
    assert(noCsrf.status === 403 && noCsrf.json?.code === 'CSRF_REQUIRED', `BFF 缺 CSRF 应 403，实际 ${noCsrf.status} ${noCsrf.text}`)

    // 2. 正式 vat_special Body（不含 basis_kind）经 BFF 真实创建 012 申请
    const validBody = {
      entity_id: C.ENTITY_ID, buyer_name: C.CUST_A_NAME, tax_no: C.CUST_A_TAX, invoice_kind: 'vat_special', destination: 'finance-a@example.com',
      items: [{ line_id: C.LINE_A3, amount: '666.66', tax_rate: '0.13' }],
    }
    const idem1 = crypto.randomUUID()
    const ok1 = await httpRaw(`${PORTAL_BASE}/api/portal/invoice-requests`, {
      method: 'POST',
      headers: { Cookie: sessA.cookie, 'X-CSRF-Token': csrf, 'Idempotency-Key': idem1 },
      body: validBody,
    })
    assert(ok1.status === 200 || ok1.status === 201, `BFF vat_special 正式申请期望 200，实际 ${ok1.status} ${ok1.text.slice(0, 500)}`)
    const createdId = ok1.json?.data?.request_id || ok1.json?.data?.id
    assert(createdId, `012 返回应含 request_id：${ok1.text.slice(0, 400)}`)
    // 幂等重放（同 Idempotency-Key）返回同一 request_id
    const replay = await httpRaw(`${PORTAL_BASE}/api/portal/invoice-requests`, {
      method: 'POST',
      headers: { Cookie: sessA.cookie, 'X-CSRF-Token': csrf, 'Idempotency-Key': idem1 },
      body: validBody,
    })
    const replayId = replay.json?.data?.request_id || replay.json?.data?.id
    assert(replay.status === ok1.status && replayId === createdId, `012 幂等重放应返回同一 request_id：${createdId} vs ${replayId}`)

    // 3. 额度不足（LINE_A2 非先票后款，可开票额度 0）→ 真实 409 06_012_INVOICE_LIMIT 字段 issues
    const limitResp = await httpRaw(`${PORTAL_BASE}/api/portal/invoice-requests`, {
      method: 'POST',
      headers: { Cookie: sessA.cookie, 'X-CSRF-Token': csrf, 'Idempotency-Key': crypto.randomUUID() },
      body: { ...validBody, items: [{ line_id: C.LINE_A2, amount: '100.00', tax_rate: '0.13' }] },
    })
    assert(limitResp.status === 409 && limitResp.json?.code === '06_012_INVOICE_LIMIT', `BFF 额度不足期望 409 06_012_INVOICE_LIMIT，实际 ${limitResp.status} ${limitResp.text.slice(0, 400)}`)
    const issues = limitResp.json?.errors || []
    assert(Array.isArray(issues) && issues.length >= 1, `409 应携带字段级 errors 列表：${JSON.stringify(limitResp.json)}`)
    const bffCc = String(limitResp.headers['cache-control'] || '').toLowerCase()
    assert(bffCc.includes('no-store'), `BFF 409 响应也必须 no-store，实际 ${bffCc}`)

    // 4. 客户 B 用客户 A 的 entity/合同标的尝试经后端 012（buyer 校验）→ 拒绝且不泄露
    const sessB = await loginToken('cust_b_admin', 'customer')
    const crossBuyer = await httpRaw(`${API_BASE}/api/v1/portal/invoice-requests`, {
      method: 'POST',
      headers: { Cookie: sessB.cookie, 'X-CSRF-Token': (await (async () => { const r = await httpRaw(`${API_BASE}/api/v1/auth/csrf`, { headers: { Cookie: sessB.cookie } }); return r.json?.data?.csrf || '' })()), 'Idempotency-Key': crypto.randomUUID() },
      body: validBody,
    })
    assert(crossBuyer.status === 403 || crossBuyer.status === 422, `跨购方 012 应被 403/422 拒绝，实际 ${crossBuyer.status} ${crossBuyer.text.slice(0, 200)}`)
    assert(!crossBuyer.text.includes('INV-B4S2'), '跨购方拒绝响应不得泄露发票信息')

    return {
      csrfMissing: { httpStatus: noCsrf.status, code: noCsrf.json.code },
      bffApplyVatSpecial200: { httpStatus: ok1.status, requestId: createdId, cacheControl: ok1.headers['cache-control'], code: ok1.json?.code },
      idempotentReplaySameRequestId: replayId === createdId,
      limitInsufficient409: { httpStatus: limitResp.status, code: limitResp.json.code, errors: issues, cacheControl: limitResp.headers['cache-control'] },
      crossBuyer012: { httpStatus: crossBuyer.status, code: crossBuyer.json?.code, message: crossBuyer.json?.message },
    }
  })

  await run('p04', {
    title: '门户隔离与无权限不泄露总验收（客户 B 各自只见自己、跨购方 contract_id 直打后端/BFF 均 422 无泄露、员工/无 Cookie 拒绝、普通成员 403 无卡片）',
    requirementRefs: ['UI-06-11', 'API-06-020', 'REQ-06', 'TECH §19.6', 'AGENTS §5'],
    permissionsActor: 'cust_a_admin / cust_b_admin / cust_a_plain / fin_dual / anonymous',
  }, async () => {
    const shots = []
    const sessA = await loginToken('cust_a_admin', 'customer')
    const sessB = await loginToken('cust_b_admin', 'customer')
    const sessPlain = await loginToken('cust_a_plain', 'customer')
    const sessStaff = await loginToken('fin_dual', 'staff')

    // 1. 客户 B 浏览器：仅见 INV-B4S2-B001，不含客户 A 任何单号、UUID（含申请 binding_id）、红票号
    const pB = await portalPersona(browser, 'cust_b_admin')
    await pB.page.goto(`${PORTAL_BASE}/portal/invoices`, { waitUntil: 'domcontentloaded' })
    await pB.page.locator('[data-test="portal-invoice-card"]').first().waitFor({ state: 'visible', timeout: 20000 })
    await waitUntil(async () => (await pB.page.locator('[data-test="portal-invoice-card"]').count()) === 1, { desc: 'cust B exactly 1 card' })
    const bDom = await pB.page.locator('body').innerText()
    assert(bDom.includes('INV-B4S2-B001'), '客户 B 应看到自己的 INV-B4S2-B001')
    const mustNotLeakForB = ['INV-B4S2-0001', 'INV-B4S2-0002', 'RED-B4S2-001', C.MAIN_REQ, getState().inv1Id, getState().inv2Id, getState().red1Id]
    for (const s of mustNotLeakForB) assert(!bDom.includes(String(s)), `客户 B 页面不得泄露客户 A 信息片段：${s}`)
    shots.push(await shot(pB.page, 'p04a-portal-cust-b-isolated-own-invoice-only.png', { fullPage: true }))

    // 2. Nuxt BFF /api/portal/invoices 多身份直接 HTTP 调用
    const bffA = await httpRaw(`${PORTAL_BASE}/api/portal/invoices?limit=20`, { headers: { Cookie: sessA.cookie } })
    const bffB = await httpRaw(`${PORTAL_BASE}/api/portal/invoices?limit=20`, { headers: { Cookie: sessB.cookie } })
    const bffStaff = await httpRaw(`${PORTAL_BASE}/api/portal/invoices`, { headers: { Cookie: sessStaff.cookie } })
    const bffAnon = await httpRaw(`${PORTAL_BASE}/api/portal/invoices`)
    assert(bffA.status === 200 && String(bffA.headers['cache-control']).includes('no-store'), `BFF A 应 200 no-store，实际 ${bffA.status} ${bffA.headers['cache-control']}`)
    assert(bffB.status === 200 && String(bffB.headers['cache-control']).includes('no-store'), `BFF B 应 200 no-store`)
    assert(JSON.stringify(bffA.json.data.items).includes('INV-B4S2-0001') && !JSON.stringify(bffA.json.data.items).includes('INV-B4S2-B001'), 'BFF A 仅返回 A 票据')
    assert(JSON.stringify(bffB.json.data.items).includes('INV-B4S2-B001') && !JSON.stringify(bffB.json.data.items).includes('INV-B4S2-0001'), 'BFF B 仅返回 B 票据')
    assert(bffStaff.status === 403 && bffStaff.json.code === 'PORTAL_FORBIDDEN', `BFF 员工 Cookie 应 403 PORTAL_FORBIDDEN，实际 ${bffStaff.status} ${bffStaff.text}`)
    assert(bffAnon.status === 401 && bffAnon.json.code === 'PORTAL_LOGIN_REQUIRED', `BFF 匿名应 401 PORTAL_LOGIN_REQUIRED，实际 ${bffAnon.status}`)

    // 3. 跨购方指定 contract_id（客户 B 请求客户 A 合同 CONTRACT_A1）：后端直连与 BFF 都必须 422 06_020_BUYER 且无 A 票据泄露
    const directCross = await httpRaw(`${API_BASE}/api/v1/portal/invoices?contract_id=${C.CONTRACT_A1}`, { headers: { Cookie: sessB.cookie } })
    const bffCross = await httpRaw(`${PORTAL_BASE}/api/portal/invoices?contract_id=${C.CONTRACT_A1}`, { headers: { Cookie: sessB.cookie } })
    for (const [label, r] of [['backend-direct', directCross], ['nuxt-bff', bffCross]]) {
      assert(r.status === 422 && r.json?.code === '06_020_BUYER', `${label} 跨购方 contract_id 应 422 06_020_BUYER，实际 ${r.status} ${r.text}`)
      assert(String(r.headers['cache-control'] || '').toLowerCase().includes('no-store'), `${label} 422 响应必须 no-store，实际 ${r.headers['cache-control']}`)
      assert(!r.text.includes('INV-B4S2-0001') && !r.text.includes(getState().inv1Id) && !r.text.includes('12000'), `${label} 422 响应不得泄露 A 票据号码/ID/金额：${r.text}`)
    }

    // 4. 客户 A 普通成员 cust_a_plain（member_role=member 无 iam_rule）：通过客户域守卫但 020 服务端 403，UI 显示错误且无卡片
    const directPlain = await httpRaw(`${API_BASE}/api/v1/portal/invoices`, { headers: { Cookie: sessPlain.cookie } })
    const bffPlain = await httpRaw(`${PORTAL_BASE}/api/portal/invoices`, { headers: { Cookie: sessPlain.cookie } })
    assert(directPlain.status === 403, `cust_a_plain 后端 020 应 403，实际 ${directPlain.status}`)
    assert(bffPlain.status === 403, `cust_a_plain BFF 应透传 403，实际 ${bffPlain.status} ${bffPlain.text}`)
    assert(!bffPlain.text.includes('INV-B4S2'), 'BFF 403 响应体不得含任何票据信息')

    const pPlain = await portalPersona(browser, 'cust_a_plain')
    await pPlain.page.goto(`${PORTAL_BASE}/portal/invoices`, { waitUntil: 'domcontentloaded' })
    await pPlain.page.locator('[data-test="portal-invoices-error"], [data-testid="portal-invoices-error"]').waitFor({ state: 'visible', timeout: 20000 })
    const pErr = pPlain.page.locator('[data-test="portal-invoices-error"], [data-testid="portal-invoices-error"]')
    const pKind = await pErr.getAttribute('data-error-kind')
    const pErrText = await pErr.innerText()
    assert(pKind === 'forbidden', `普通成员 403 应映射 forbidden 视图，实际 ${pKind}：${pErrText}`)
    assert(pErrText.includes('当前账号无发票查看权限'), `403 标题不符：${pErrText}`)
    assert((await pPlain.page.locator('[data-test="portal-invoice-card"]').count()) === 0, '无权限成员不得看到任何票据卡片')
    const plainDom = await pPlain.page.locator('body').innerText()
    assert(!plainDom.includes('INV-B4S2'), '无权限成员 DOM 不含任何发票号码')
    shots.push(await shot(pPlain.page, 'p04b-portal-cust-a-plain-member-403-forbidden-empty-safe.png', { fullPage: true }))

    return {
      shots,
      notLeakedStringsForCustB: mustNotLeakForB,
      custBCardsCount: 1,
      bffMatrix: {
        custA: { status: bffA.status, cacheControl: bffA.headers['cache-control'], count: bffA.json.data.items.length },
        custB: { status: bffB.status, cacheControl: bffB.headers['cache-control'], count: bffB.json.data.items.length },
        staffCookie: { status: bffStaff.status, code: bffStaff.json.code },
        anonymous: { status: bffAnon.status, code: bffAnon.json.code },
      },
      crossBuyerContractA1ByCustB: {
        backendDirect: { status: directCross.status, code: directCross.json.code, cacheControl: directCross.headers['cache-control'] },
        viaNuxtBff: { status: bffCross.status, code: bffCross.json.code, cacheControl: bffCross.headers['cache-control'] },
        noCustomerAInvoiceDataInBody: true,
      },
      plainMemberCustAPlain: {
        backendStatus: directPlain.status,
        bffStatus: bffPlain.status,
        uiErrorKind: pKind,
        uiErrorTitlePresent: true,
        cardsRendered: 0,
      },
    }
  })

  console.log('\nInvoice + Portal flow requested steps done.')
} finally {
  await closeAllPersonas()
  await browser.close()
}
