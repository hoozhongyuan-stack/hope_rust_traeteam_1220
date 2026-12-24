import crypto from 'node:crypto'
import { api, apiOrThrow, fillByTest, clickByTest, selectOption, shot, sql, escapeSql, uiLogin, getRecordAny, listRecordsAny, ENV } from './e2e-b2-helpers.mjs'

const ROLE_SALES = '01900000-0000-7000-8000-000000000003'
const ROLE_SALES_MGR = '01900000-0000-7000-8000-000000000004'
const ROLE_CUSTOMER_MEMBER = '01900000-0000-7000-8000-000000000009'

function genPhone(prefix = '136') {
  return prefix + String(Date.now()).slice(-6) + String(Math.floor(Math.random() * 100)).padStart(2, '0')
}

async function getRecordById(context, resource, id) {
  return getRecordAny(context, resource, id)
}

async function listAll(context, resource) {
  const r = await apiOrThrow(context, 'GET', `/api/v1/staff/records/${resource}`)
  return r.items || []
}

export async function setupCrmActors(browser, adminContext, state, fixtures) {
  const rs = Date.now().toString(36).slice(-5)
  const adminAcc = sql(`SELECT id FROM iam_account WHERE login='${ENV.adminLogin}'`)
  state.rs = rs
  fixtures.push({
    type: 'org_employee + iam_account + iam_binding + iam_rule（测试身份）',
    reason: 'B1 员工入职激活与 MFA 带外投递为独立长流程，为聚焦 B2 业务联调按 PRODUCT §1.3 用 SQL 夹具建立在职销售/主管/窄权限测试账号（密码哈希复用管理员，口令同为测试口令），密码不明文写库外其他位置',
  })

  function insertStaff(login, name, roleId) {
    const empId = crypto.randomUUID()
    const accId = crypto.randomUUID()
    const staffNo = `E${Date.now().toString().slice(-5)}${Math.floor(Math.random() * 90 + 10)}`
    sql(`INSERT INTO org_employee (id, staff_no, name, hired_on, state, accepts_lead, on_duty) VALUES ('${empId}', '${staffNo}', '${escapeSql(name)}', CURRENT_DATE, 'active', true, true);`)
    sql(`INSERT INTO iam_account (id, realm, login, employee_id, pwd_hash, state, mfa_required) VALUES ('${accId}', 'staff', '${login}', '${empId}', (SELECT pwd_hash FROM iam_account WHERE login='${ENV.adminLogin}'), 'active', false);`)
    sql(`INSERT INTO iam_binding (account_id, role_id, starts_at, granted_by) VALUES ('${accId}', '${roleId}', now() - interval '1 hour', '${adminAcc}');`)
    return { login, employeeId: empId, accountId: accId, roleId, password: ENV.adminPassword }
  }

  const deptId = sql(`SELECT id FROM org_dept WHERE entity_id IS NOT NULL ORDER BY created_at LIMIT 1`) || sql(`SELECT id FROM org_dept LIMIT 1`)
  const posId = sql(`SELECT id FROM org_position WHERE active = true LIMIT 1`) || sql(`SELECT id FROM org_position LIMIT 1`)
  const startsAt = new Date(Date.now() - 3600_000).toISOString()

  const salesA = insertStaff(`b2sa_${rs}`, 'B2销售甲', ROLE_SALES)
  const salesB = insertStaff(`b2sb_${rs}`, 'B2销售乙', ROLE_SALES)
  const mgr = insertStaff(`b2mgr_${rs}`, 'B2销售主管', ROLE_SALES_MGR)

  // 主岗任职通过 B1 真实 HTTP 接口 POST /employees/{id}/assignments 建立（assign_one_lead 强制校验 primary_job 有效主岗）
  for (const emp of [salesA, salesB, mgr]) {
    await apiOrThrow(adminContext, 'POST', `/api/v1/staff/employees/${emp.employeeId}/assignments`, {
      body: { dept_id: deptId, position_id: posId, primary_job: true, starts_at: startsAt },
    })
  }
  // 迁移 0010（B2-QA-01）权限收敛适配夹具：
  // 汇报链 admin → mgr → salesA/salesB（org_assignment.manager_id）；bootstrap admin 显式加绑 sales_manager 并显式授予 crm_sensitive/customer_transfer。
  const adminEmpId = sql(`SELECT employee_id FROM iam_account WHERE login='${ENV.adminLogin}'`)
  sql(`UPDATE org_assignment SET manager_id='${mgr.employeeId}', row_version=row_version+1 WHERE employee_id IN ('${salesA.employeeId}','${salesB.employeeId}') AND primary_job=true`)
  sql(`UPDATE org_assignment SET manager_id='${adminEmpId}', row_version=row_version+1 WHERE employee_id='${mgr.employeeId}' AND primary_job=true`)
  sql(`INSERT INTO iam_binding (account_id, role_id, starts_at, granted_by) VALUES ('${adminAcc}', '${ROLE_SALES_MGR}', now() - interval '1 hour', '${adminAcc}')`)
  sql(`INSERT INTO iam_rule (account_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES ('${adminAcc}', 'crm_sensitive', 'customer_transfer', 'allow', 'all_authorized', '{}', '{}', now() - interval '1 hour')`)
  fixtures.push({
    type: '组织汇报关系与显式角色授权夹具（迁移 0010 权限收敛后）',
    reason: 'org_admin 默认已移除 crm_* 规则、sales_manager 业务数据收敛 self_and_subordinates；为测试团队与显式授权路径，按 03 测试夹具模式给 bootstrap admin 显式加绑 sales_manager 角色与 crm_sensitive/customer_transfer 授权，并以 manager_id 建立 admin→mgr→salesA/B 汇报链；另建纯 org_admin 对照账号实测默认 403',
  })
  const pureAdmin = insertStaff(`b2poa_${rs}`, 'B2纯组织管理员对照', '01900000-0000-7000-8000-000000000001')
  const siteOp = insertStaff(`b2sop_${rs}`, 'B2官网运营最小权限员', '01900000-0000-7000-8000-000000000002')
  state.pureOrgAdmin = pureAdmin
  state.siteOp = siteOp
  fixtures[fixtures.length - 1].type = 'org_employee + iam_account + iam_binding（测试员工身份，主岗任职走真实 HTTP API-09-006）'

  // 窄权限角色：拥有 crm_lead list/read/update（触发前端代理权限点显示「核实有效」），但无 sm0201-1-a02 权限
  const narRoleId = crypto.randomUUID()
  sql(`INSERT INTO iam_role (id, realm, code, name, scope, builtin, active) VALUES ('${narRoleId}', 'staff', 'b2_narrow_${rs}', 'B2目录盲区锁定测试角色', '{}', false, true);`)
  for (const act of ['list', 'read', 'update']) {
    sql(`INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES ('${narRoleId}', 'crm_lead', '${act}', 'allow', 'all_authorized', '{}', '{}', now() - interval '1 hour');`)
  }
  const narrow = insertStaff(`b2nar_${rs}`, 'B2窄权限员', narRoleId)
  narrow.roleId = narRoleId
  await apiOrThrow(adminContext, 'POST', `/api/v1/staff/employees/${narrow.employeeId}/assignments`, {
    body: { dept_id: deptId, position_id: posId, primary_job: true, starts_at: startsAt },
  })

  state.salesA = salesA
  state.salesB = salesB
  state.mgr = mgr
  state.narrow = narrow

  // 浏览器 UI 真实登录
  const mgrUI = await uiLogin(browser, { login: mgr.login, password: mgr.password })
  const saUI = await uiLogin(browser, { login: salesA.login, password: salesA.password })
  const sbUI = await uiLogin(browser, { login: salesB.login, password: salesB.password })
  const pureAdminUI = await uiLogin(browser, { login: pureAdmin.login, password: pureAdmin.password })
  Object.assign(state, { mgrUI, saUI, sbUI, pureAdminUI })

  // 流程与阶段已由后端 fe33f80 提供真实 HTTP 写接口（API-02-028/029/sm0221-1），不再使用 SQL 夹具
  fixtures.push({
    type: '已改用真实 HTTP：crm_pipeline / crm_stage 建档与启用（API-02-028/029/sm0221-1）',
    reason: '原 TECH §12.7 顺延的销售流程/阶段写接口已挂载，本脚本改由销售主管真实 HTTP 创建并启用，不再写 SQL 夹具',
  })
  const mgrCtxHttp = mgrUI.context
  const pipeData = await apiOrThrow(mgrCtxHttp, 'POST', '/api/v1/staff/definitions/crm-pipeline', {
    body: { code: `B2_PIPE_${rs}`, name: 'B2联调标准软件销售流程', criteria: {} },
  })
  const pipeId = pipeData.id
  const mkStage = (name, sort, probability, outcome) =>
    apiOrThrow(mgrCtxHttp, 'POST', '/api/v1/staff/definitions/crm-stage', {
      body: { pipeline_id: pipeId, name, sort, probability, required_data: {}, skip_allowed: false, outcome },
    })
  const s1 = (await mkStage('初步沟通', 1, '0.10', 'open')).id
  const s2 = (await mkStage('方案报价', 2, '0.40', 'open')).id
  const sw = (await mkStage('已成交', 90, '1', 'won')).id
  const pipeRow = await getRecordAny(mgrCtxHttp, 'crm-pipeline', pipeId)
  const enabledPipe = await apiOrThrow(mgrCtxHttp, 'POST', `/api/v1/staff/actions/crm-pipeline/${pipeId}/sm0221-1-a01`, {
    version: pipeRow.row_version,
    body: { reason: '联调流程已配置阶段，启用供新建商机选用' },
  })
  if (!enabledPipe.enabled) throw new Error('HTTP 启用销售流程失败')
  state.pipeId = pipeId
  state.stageS1Id = s1
  state.stageS2Id = s2
  state.stageWonId = sw

  async function createCustomerMember(loginPrefix, customerId, contactId, name, memberRole = 'member') {
    const login = `${loginPrefix}_${rs}`
    const accId = crypto.randomUUID()
    const memberId = crypto.randomUUID()
    sql(`INSERT INTO iam_account (id, realm, login, pwd_hash, state, mfa_required) VALUES ('${accId}', 'customer', '${login}', (SELECT pwd_hash FROM iam_account WHERE login='${ENV.adminLogin}'), 'active', false);`)
    sql(`INSERT INTO iam_member (id, account_id, customer_id, contact_id, state, approved_by, approved_at, display_name, member_role) VALUES ('${memberId}', '${accId}', '${customerId}', '${contactId}', 'active', '${adminAcc}', now(), '${escapeSql(name)}', '${memberRole}');`)
    sql(`INSERT INTO iam_binding (account_id, role_id, member_id, starts_at, granted_by) VALUES ('${accId}', '${ROLE_CUSTOMER_MEMBER}', '${memberId}', now() - interval '1 hour', '${adminAcc}');`)
    return { login, password: ENV.adminPassword, accountId: accId, memberId, contactId }
  }

  async function createCustomerByApi(context, name, extra = {}) {
    const d = await apiOrThrow(context, 'POST', '/api/v1/staff/customers', {
      body: { name, kind: 'enterprise', source: '联调测试', ...extra },
    })
    const cid = d.customer_id || d.id
    if (cid) return cid
    const rows = await listAll(context, 'crm-customer')
    return rows.find((r) => r.name === name)?.id
  }

  return { createCustomerMember, createCustomerByApi }
}

export async function runCrmScenarios({ runScenario, state, actors, adminContext, browser, fixtures }) {
  const S = state
  const mgrCtx = S.mgrUI.context
  const saCtx = S.saUI.context
  const mgrPage = S.mgrUI.page
  const saPage = S.saUI.page

  await runScenario('E2E-08', '线索建档、pending 仅主管可见且入池 pool 后共享掩码、批量部分失败回执与 UI 分配、销售按钮裁剪', {
    uiCodes: ['UI-02-02'],
    mode: 'UI + 跨角色 API 验证',
    fixturesUsed: ['销售/主管测试账号 SQL 夹具（已在 fixtures 登记）'],
  }, async (c) => {
    await mgrPage.goto('/crm/leads', { waitUntil: 'networkidle' })
    const laTitle = `联调线索甲-${S.rs}`
    const lbTitle = `联调线索乙-${S.rs}`
    const laPhone = genPhone('136')
    const lbPhone = genPhone('135')
    S.laPhone = laPhone
    S.lbPhone = lbPhone

    async function createLeadUI(title, phone) {
      await clickByTest(mgrPage, 'create-lead-btn')
      const dlg = mgrPage.locator('[data-test="create-lead-dialog"]')
      await fillByTest(dlg, 'lead-title', title)
      await fillByTest(dlg, 'lead-company', `${title}有限公司`)
      await fillByTest(dlg, 'lead-phone', phone)
      await clickByTest(dlg, 'submit-lead-btn')
      await mgrPage.waitForTimeout(900)
    }
    await createLeadUI(laTitle, laPhone)
    await createLeadUI(lbTitle, lbPhone)
    const lnTitle = `联调线索窄测-${S.rs}`
    await createLeadUI(lnTitle, genPhone('134'))
    await shot(mgrPage, '19-manager-leads-pending.png')

    const allLeads = await listAll(mgrCtx, 'crm-lead')
    const la = allLeads.find((l) => l.title === laTitle)
    const lb = allLeads.find((l) => l.title === lbTitle)
    const ln = allLeads.find((l) => l.title === lnTitle)
    c.check('主管 UI 新建 3 条线索落库（业务 new / 归属 pending）', Boolean(la && lb && ln && la.assignment === 'pending'), `found=${[la, lb, ln].map(Boolean).join(',')}`)
    if (!la || !lb || !ln) throw new Error('线索未全部创建')
    S.laId = la.id
    S.lbId = lb.id
    S.lnId = ln.id
    S.laCode = la.code

    // 最终口径（484013b B2-D-21，01 §2.5 / SM0201-2）：pending 待分配线索不是公海，仅 all_authorized 主管/管理员可见与分配；
    // 普通销售列表不含 pending 且直读详情 403；入池 assignment='pool' 后才共享给销售只读且手机号默认掩码。
    const saBefore = await listAll(saCtx, 'crm-lead')
    const mgrBefore = await listAll(mgrCtx, 'crm-lead')
    const saReadPending = await api(saCtx, 'GET', `/api/v1/staff/records/crm-lead/${la.id}`)
    c.check('pending 口径（销售不可见/详情403，主管可见）：销售列表不含 pending la 且直读 403，主管列表含 la', !saBefore.some((l) => l.id === la.id) && saReadPending.status === 403 && mgrBefore.some((l) => l.id === la.id), `salesHasLa=${saBefore.some((l) => l.id === la.id)}, salesDetailHTTP=${saReadPending.status}, mgrHasLa=${mgrBefore.some((l) => l.id === la.id)}`)

    // 用独立线索 laPend 做「pending → 入池 pool → 销售共享掩码」全链路（不改变 la 供后续批量分配断言使用）
    const lpPhone = genPhone('131')
    const lpCreate = await apiOrThrow(mgrCtx, 'POST', '/api/v1/staff/leads', { body: { title: `入池共享验证线索-${S.rs}`, source: 'pending转pool测试', phone: lpPhone } })
    const lpId = lpCreate.lead_id
    const poolP = await apiOrThrow(mgrCtx, 'POST', '/api/v1/staff/definitions/crm-pool', {
      body: { code: `p08pool${Date.now().toString(36).slice(-4)}`, kind: 'lead', scope: {}, first_hours: 24, lead_days: 7, customer_days: 15, daily_limit: 50, holding_limit: 50, cooldown_days: 3, reminder: {} },
    })
    const toPool = await apiOrThrow(mgrCtx, 'POST', `/api/v1/staff/actions/crm-lead/${lpId}/sm0201-2-a03`, { body: { reason: 'pending 入公海验证 pool 共享', pool_id: poolP.id } })
    const saAfterPool = await listAll(saCtx, 'crm-lead')
    const lpForSales = saAfterPool.find((l) => l.id === lpId)
    const lpDetailHttp = await api(saCtx, 'GET', `/api/v1/staff/records/crm-lead/${lpId}`)
    const lpDetailMasked = lpDetailHttp.status === 200 && JSON.stringify(lpDetailHttp.data).includes('****') && !lpDetailHttp.text.includes(lpPhone)
    c.check('入池 pool 后共享且掩码：sm0201-2-a03 入池 assignment=pool，销售甲列表可见且详情 200、手机号默认掩码不含明文', toPool.state !== 'cancelled' && (await getRecordById(mgrCtx, 'crm-lead', lpId)).assignment === 'pool' && Boolean(lpForSales) && lpDetailMasked, `assignment=pool, salesListHas=${Boolean(lpForSales)}, detailHTTP=${lpDetailHttp.status}`)
    const privateForB = await apiOrThrow(mgrCtx, 'POST', '/api/v1/staff/leads', { body: { title: `他人私海隔离线索-${S.rs}`, source: '私海隔离测试', phone: genPhone('133') } })
    const privLeadId = privateForB.lead_id
    await apiOrThrow(mgrCtx, 'POST', '/api/v1/staff/leads/assignments', {
      body: { items: [{ lead_id: privLeadId, row_version: 1, employee_id: S.salesB.employeeId }], reason: '分配给销售乙验证他人私海隔离' },
    })
    const saPrivateList = await listAll(saCtx, 'crm-lead')
    const saReadPriv = await api(saCtx, 'GET', `/api/v1/staff/records/crm-lead/${privLeadId}`)
    c.check('私海数据范围隔离仍严格生效：归属销售乙的 assigned 私海线索不出现在销售甲列表且销售甲直读返回 403', !saPrivateList.some((l) => l.id === privLeadId) && saReadPriv.status === 403, `inList=${saPrivateList.some((l) => l.id === privLeadId)}, directHTTP=${saReadPriv.status}`)

    // API 部分失败批量分配：La 合法版本给 salesA，Lb 故意给错误版本 9999 给 salesB
    const freshLa = await getRecordById(mgrCtx, 'crm-lead', la.id)
    const batch1 = await apiOrThrow(mgrCtx, 'POST', '/api/v1/staff/leads/assignments', {
      body: {
        items: [
          { lead_id: la.id, row_version: freshLa.row_version, employee_id: S.salesA.employeeId },
          { lead_id: lb.id, row_version: 9999, employee_id: S.salesB.employeeId },
        ],
        reason: '部分失败回执联调',
      },
    })
    const results = batch1.results || []
    const okCnt = results.filter((r) => r.ok === true).length
    const failCnt = results.filter((r) => r.ok === false).length
    c.check('批量分配逐项返回 ok:true/false 部分成功结果', okCnt === 1 && failCnt === 1, `results=${JSON.stringify(results)}`)

    // 失败行重读最新 row_version 后只重试失败项
    const freshLb = await getRecordById(mgrCtx, 'crm-lead', lb.id)
    const retryRes = await apiOrThrow(mgrCtx, 'POST', '/api/v1/staff/leads/assignments', {
      body: { items: [{ lead_id: lb.id, row_version: freshLb.row_version, employee_id: S.salesA.employeeId }], reason: '重读版本后重试失败项' },
    })
    c.check('仅重试失败项成功且 Lb 归属到销售甲', (retryRes.results || []).every((r) => r.ok === true), `retry=${JSON.stringify(retryRes.results)}`)

    // UI 批量分配弹窗给 Ln 分配给 salesA
    await mgrPage.reload({ waitUntil: 'networkidle' })
    await mgrPage.locator('.el-table__body tr').filter({ hasText: lnTitle }).locator('.el-checkbox').first().click()
    await clickByTest(mgrPage, 'batch-assign-btn')
    const adlg = mgrPage.locator('[data-test="assign-leads-dialog"]')
    if ((await adlg.locator('input[data-test="assign-employee-input"]').count()) > 0) {
      await fillByTest(adlg, 'assign-employee-input', S.salesA.employeeId)
    } else {
      await selectOption(mgrPage, adlg, '[data-test="assign-employee-select"]', 'B2销售甲')
    }
    await clickByTest(adlg, 'submit-assign-btn')
    await mgrPage.waitForTimeout(1200)
    const lnAfter = await getRecordById(mgrCtx, 'crm-lead', ln.id)
    c.check('UI 批量分配弹窗分配成功（Ln 归属销售甲）', lnAfter.owner_id === S.salesA.employeeId && lnAfter.assignment === 'assigned', `ln=${JSON.stringify({ owner_id: lnAfter.owner_id, assignment: lnAfter.assignment })}`)

    // 销售甲登录 UI 检查入口裁剪
    await saPage.goto('/crm/leads', { waitUntil: 'networkidle' })
    await saPage.waitForTimeout(600)
    const assignBtnCount = await saPage.locator('[data-test="batch-assign-btn"]').count()
    const meData = await apiOrThrow(saCtx, 'GET', '/api/v1/auth/me')
    const permApis = (meData.permissions || []).map((p) => p.api_id)
    c.check('销售 me.permissions 不含 assign/transfer/collaborator 权限码', !permApis.includes('API-02-003') && !permApis.includes('API-02-023') && !permApis.includes('API-02-011'), `hasAssign=${permApis.includes('API-02-003')}`)
    c.check('销售页面「批量分配」按钮完全隐藏（按权限裁剪）', assignBtnCount === 0, `buttonCount=${assignBtnCount}`)
    await shot(saPage, '20-sales-leads-no-assign-button.png')
  })

  await runScenario('E2E-09', '跟进有效性分类口径（CT-B01 未接通算尝试不算响应）与销售核实有效流转', {
    uiCodes: ['UI-02-08', 'UI-02-02'],
    mode: 'UI 写跟进 + API 对照 + UI 状态流转',
    fixturesUsed: [],
  }, async (c) => {
    await saPage.goto(`/crm/follows?lead=${S.laId}&create=1`, { waitUntil: 'networkidle' })
    await saPage.waitForTimeout(1200)
    await selectOption(saPage, saPage, '[data-test="follow-target-select"]', S.laCode)
    await fillByTest(saPage, 'follow-body-input', '首次电话沟通，客户明确 Q1 有预算采购计划')
    await clickByTest(saPage, 'submit-follow-btn')
    try {
      await saPage.locator('[data-test="follow-server-result"]').waitFor({ state: 'visible', timeout: 12000 })
    } catch (e) {
      const panelText = await saPage.locator('[data-test="quick-follow-panel"]').innerText().catch(() => '')
      throw new Error(`跟进回执未出现，面板内容：${panelText.slice(0, 500)}`)
    }
    const resultText = await saPage.locator('[data-test="follow-server-result"]').innerText()
    c.check('有效外呼结果回执 actual_attempt=true 且 is_valid=true', resultText.includes('actual_attempt = true') && resultText.includes('is_valid = true'), resultText.replace(/\n/g, ' | '))

    const la1 = await getRecordById(saCtx, 'crm-lead', S.laId)
    c.check('有效跟进后线索 new→working 且记录 first_attempt_at 与 first_response_at', la1.status === 'working' && Boolean(la1.first_attempt_at) && Boolean(la1.first_response_at), `status=${la1.status}`)

    // Lb 未接通外呼（API 真实调用）：算 actual_attempt 但不算 is_valid / first_response_at
    const lbFollow = await apiOrThrow(saCtx, 'POST', '/api/v1/staff/follows', {
      body: { lead_id: S.lbId, method: 'phone', happened_at: new Date().toISOString(), body: '第一次外呼客户未接听，稍后重拨', outcome: '未接通' },
    })
    const lbAfter = await getRecordById(saCtx, 'crm-lead', S.lbId)
    c.check('未接通算首次真实尝试（actual_attempt=true）但不写 first_response_at、不顺延 7 天有效沟通（is_valid=false）', lbFollow.actual_attempt === true && lbFollow.is_valid === false && Boolean(lbAfter.first_attempt_at) && !lbAfter.first_response_at, `follow=${JSON.stringify(lbFollow)}, first_response_at=${lbAfter.first_response_at}`)
    await shot(saPage, '21-follow-validity-result.png')

    // UI 核实有效
    await saPage.goto('/crm/leads', { waitUntil: 'networkidle' })
    const rowA = saPage.locator('.el-table__body tr').filter({ hasText: S.laCode }).first()
    await rowA.getByRole('button', { name: '核实有效', exact: true }).click()
    const actDlg = saPage.locator('.el-dialog:visible').last()
    await fillByTest(actDlg, 'lead-act-reason', '需求与预算已确认，核实为有效线索')
    await clickByTest(actDlg, 'submit-lead-act')
    await saPage.waitForTimeout(1200)
    const la2 = await getRecordById(saCtx, 'crm-lead', S.laId)
    c.check('UI 线索「核实有效」sm0201-1-a02 流转 working→valid（目录盲区代理权限实测可用）', la2.status === 'valid', `status=${la2.status}`)

    // Lb 核实有效（供转化部分失败测试）
    const lbFresh = await getRecordById(saCtx, 'crm-lead', S.lbId)
    await apiOrThrow(saCtx, 'PATCH', `/api/v1/staff/records/crm-lead/${S.lbId}`, {
      version: lbFresh.row_version,
      body: { company: `部分失败验证企业${S.rs}` },
    })
    const lbF2 = await getRecordById(saCtx, 'crm-lead', S.lbId)
    await apiOrThrow(saCtx, 'POST', `/api/v1/staff/actions/crm-lead/${S.lbId}/sm0201-1-a02`, { version: lbF2.row_version, body: { reason: '核实有效供转化测试' } })
  })

  await runScenario('E2E-10', '线索转化向导全成功 + 重复转化服务端 409 拒绝不建第二客户', {
    uiCodes: ['UI-02-04', 'API-02-006'],
    mode: 'UI 向导 + 重复请求校验',
    fixturesUsed: [],
  }, async (c) => {
    await saPage.goto(`/crm/conversions?lead=${S.laId}`, { waitUntil: 'networkidle' })
    await saPage.waitForTimeout(500)
    await clickByTest(saPage, 'run-convert-btn')
    await saPage.locator('[data-test="convert-success-result"]').waitFor({ state: 'visible', timeout: 15000 })
    await shot(saPage, '22-convert-success.png')

    const laAfter = await getRecordById(saCtx, 'crm-lead', S.laId)
    const conversions = await listAll(saCtx, 'crm-conversion')
    const convRow = conversions.find((r) => r.lead_id === S.laId)
    S.customerAId = convRow?.customer_id || laAfter.merged_to
    // 转化后 customer_id 从 conversion 表取最准
    const convsAll = await listAll(adminContext, 'crm-conversion')
    const convA = convsAll.find((r) => r.lead_id === S.laId)
    S.customerAId = convA?.customer_id || S.customerAId
    c.check('UI 转化完成：生成 customer_id、原线索 status=converted 且 completedCustomerId 面板保留不丢失', laAfter.status === 'converted' && Boolean(S.customerAId), `customerAId=${S.customerAId}`)

    // 获取客户名称供后续筛选
    const custA = await getRecordById(adminContext, 'crm-customer', S.customerAId)
    S.customerAName = custA.name

    // 重复转化：带新 Idempotency-Key 再发一次
    const laFresh = await getRecordById(saCtx, 'crm-lead', S.laId)
    const repeat = await api(saCtx, 'POST', `/api/v1/staff/leads/${S.laId}/conversion`, {
      body: { new_name: '重复客户不应创建', kind: 'enterprise' },
      version: laFresh.row_version,
      idemKey: `dup-convert-${crypto.randomUUID()}`,
    })
    const custAfter = (await listAll(adminContext, 'crm-customer')).filter((x) => x.name === S.customerAName)
    c.check('已转化线索重复发起转化返回非 2xx（防二次建档）且原客户记录唯一', repeat.status >= 400 && custAfter.length === 1, `repeatHTTP=${repeat.status}, code=${repeat.json?.code}, customers=${custAfter.length}`)
  })

  await runScenario('E2E-11', '线索转化部分失败（受控注入第3步一次性 503）只重试未完成步骤且不重复建客户', {
    uiCodes: ['UI-02-04'],
    mode: 'UI 真实转化 + Playwright 单次故障注入 + 真实后端恢复重试',
    fixturesUsed: [],
  }, async (c) => {
    await saPage.goto(`/crm/conversions?lead=${S.lbId}`, { waitUntil: 'networkidle' })
    await saPage.waitForTimeout(500)
    await clickByTest(saPage, 'convert-add-contact')
    await clickByTest(saPage, 'convert-create-opp')

    const rightPanel = saPage.locator('.conv-layout .panel').last()
    await rightPanel.locator('.el-form-item').filter({ hasText: '姓名' }).locator('input').first().fill('王联系人')
    await rightPanel.locator('.el-form-item').filter({ hasText: '手机（明文非掩码）' }).locator('input').first().fill(genPhone('139'))
    await rightPanel.locator('[data-test="convert-expected"]').fill('66000.00')
    const stageInputLoc = rightPanel.locator('input[data-test="convert-stage-id-input"]')
    if ((await stageInputLoc.count()) > 0) await stageInputLoc.fill(S.stageS1Id)

    let convertPostCount = 0
    saPage.on('request', (req) => {
      if (req.method() === 'POST' && req.url().includes(`/api/v1/staff/leads/${S.lbId}/conversion`)) convertPostCount += 1
    })

    // 只拦截第一次创建商机请求返回 503，立即 unroute 让重试走真实后端
    let injected = false
    const pattern = '**/api/v1/staff/opportunities'
    const handler = async (route) => {
      if (route.request().method() === 'POST' && !injected) {
        injected = true
        await route.fulfill({ status: 503, contentType: 'application/json', body: JSON.stringify({ code: 'SIMULATED_503', message: '测试注入单次 503（仅第 3 步）', status: 'failed' }) })
      } else {
        await route.continue()
      }
    }
    await saPage.route(pattern, handler)

    await clickByTest(saPage, 'run-convert-btn')
    await saPage.locator('[data-test="convert-partial-warning"]').waitFor({ state: 'visible', timeout: 15000 })
    await shot(saPage, '23-convert-partial-warning.png')
    const beforeCount = (await listAll(adminContext, 'crm-customer')).filter((x) => x.name === `部分失败验证企业${S.rs}`).length
    c.check('部分失败时展示「转化已完成，后续事项待补」且客户仅创建 1 个（未重复）', beforeCount === 1 && convertPostCount === 1, `customerCount=${beforeCount}, convertPosts=${convertPostCount}`)

    // 重试未完成步骤
    await clickByTest(saPage, 'run-convert-btn')
    await saPage.locator('[data-test="convert-success-result"]').waitFor({ state: 'visible', timeout: 15000 })
    await shot(saPage, '24-convert-retry-success.png')

    const afterCustomers = (await listAll(adminContext, 'crm-customer')).filter((x) => x.name === `部分失败验证企业${S.rs}`)
    S.customerBId = afterCustomers[0]?.id
    const opps = (await listAll(adminContext, 'crm-opportunity')).filter((o) => o.customer_id === S.customerBId)
    S.customerB_oppId = opps[0]?.id
    c.check('重试只执行未完成步骤：转化请求总数仍=1、客户数仍=1、商机补建成功 1 个', convertPostCount === 1 && afterCustomers.length === 1 && opps.length === 1, `convertPosts=${convertPostCount}, customers=${afterCustomers.length}, opps=${opps.length}`)
  })

  await runScenario('E2E-12', '公海建池启停、线索入池、UI 领取成功与双人并发领取仅一人成功', {
    uiCodes: ['UI-02-03', 'API-02-026', 'API-02-005'],
    mode: 'UI 建池领取 + 并发 API 竞争',
    fixturesUsed: [],
  }, async (c) => {
    await mgrPage.goto('/crm/pools', { waitUntil: 'networkidle' })
    await clickByTest(mgrPage, 'create-pool-btn')
    const poolCode = `b2pool${Date.now().toString(36).slice(-4)}`
    await fillByTest(mgrPage, 'pool-code-input', poolCode)
    await clickByTest(mgrPage, 'submit-pool-btn')
    await mgrPage.waitForTimeout(1200)
    const pools = await listAll(mgrCtx, 'crm-pool')
    const pool = pools.find((p) => p.code === poolCode)
    c.check('UI 新建公海池落库且默认启用', Boolean(pool && pool.enabled === true), `pool=${JSON.stringify(pool && { id: pool.id, code: pool.code, enabled: pool.enabled })}`)
    if (!pool) throw new Error('公海池未创建')
    S.poolId = pool.id

    // 创建两条公海线索并入池
    async function makePoolLead(tag) {
      const ph = genPhone('137')
      const d = await apiOrThrow(adminContext, 'POST', '/api/v1/staff/leads', { body: { title: `公海领取${tag}-${S.rs}`, source: '公海测试', phone: ph } })
      const lid = d.lead_id
      await apiOrThrow(adminContext, 'POST', `/api/v1/staff/actions/crm-lead/${lid}/sm0201-2-a03`, {
        body: { reason: '释放进公海供领取', pool_id: pool.id },
      })
      return getRecordById(adminContext, 'crm-lead', lid)
    }
    const p1 = await makePoolLead('主管甲')
    const p1b = await makePoolLead('销售乙兜底')
    const p2 = await makePoolLead('并发丙')
    c.check('公海入池（sm0201-2-a03）将 assignment 置为 pool 且 pool_id 落入目标池', p1.assignment === 'pool' && p1.pool_id === pool.id, `p1=${p1.assignment}, pool_id=${p1.pool_id}`)

    // 1) 主管（all_authorized）在公海列表正常看到并 UI 点击领取
    await mgrPage.goto('/crm/pools', { waitUntil: 'networkidle' })
    await mgrPage.waitForTimeout(800)
    const rowP1 = mgrPage.locator('.el-table__body tr').filter({ hasText: `公海领取主管甲-${S.rs}` }).first()
    await rowP1.getByRole('button', { name: '立即领取' }).click()
    const mcDlg = mgrPage.locator('[data-test="claim-dialog"]')
    await selectOption(mgrPage, mcDlg, '[data-test="claim-pool-select"]', poolCode)
    await clickByTest(mcDlg, 'confirm-claim-btn')
    await mcDlg.locator('[data-test="claim-success"]').waitFor({ state: 'visible', timeout: 10000 })
    const p1After = await getRecordById(adminContext, 'crm-lead', p1.id)
    c.check('主管在公海列表 UI 领取成功（owner_id 变为领取人本人）', p1After.owner_id === S.mgr.employeeId && p1After.assignment === 'assigned')
    await shot(mgrPage, '25-manager-pool-claim-success.png')

    // 2) pool 公海共享口径：入池后 assignment='pool' 对销售 self_and_collab 只读可见；同时保留按编号领取兜底入口验证
    const saPoolLeads = await listAll(saCtx, 'crm-lead')
    c.check('pool 公海共享：入池后销售甲通过真实列表接口可看到公海候选记录 p1b（assignment=pool shared 读）', saPoolLeads.some((l) => l.id === p1b.id), `salesPoolVisible=${saPoolLeads.some((l) => l.id === p1b.id)}`)
    await saPage.goto('/crm/pools', { waitUntil: 'networkidle' })
    await saPage.waitForTimeout(600)
    await saPage.locator('.el-collapse-item__header').filter({ hasText: '按原单编号领取' }).click()
    await fillByTest(saPage, 'manual-claim-object-id', p1b.id)
    await fillByTest(saPage, 'manual-claim-pool-id', pool.id)
    // 版本号用真实当前值填充 input-number 内部 input
    const verInput = saPage.locator('[data-test="manual-claim-version"] input').first()
    await verInput.fill(String(p1b.row_version))
    await clickByTest(saPage, 'manual-claim-btn')
    await saPage.locator('[data-test="manual-claim-success"]').waitFor({ state: 'visible', timeout: 10000 })
    const p1bAfter = await getRecordById(adminContext, 'crm-lead', p1b.id)
    c.check('销售甲通过 UI 按编号领取公海记录成功（真实 claim 接口）', p1bAfter.owner_id === S.salesA.employeeId && p1bAfter.assignment === 'assigned')
    await shot(saPage, '26-sales-manual-pool-claim.png')

    // 并发领取 p2：两个销售同时抢同一条
    const freshP2 = await getRecordById(adminContext, 'crm-lead', p2.id)
    const [ra, rb] = await Promise.all([
      api(saCtx, 'POST', `/api/v1/staff/pools/${pool.id}/claims`, { body: { kind: 'lead', object_id: p2.id, object_version: freshP2.row_version }, version: freshP2.row_version }),
      api(S.sbUI.context, 'POST', `/api/v1/staff/pools/${pool.id}/claims`, { body: { kind: 'lead', object_id: p2.id, object_version: freshP2.row_version }, version: freshP2.row_version }),
    ])
    const p2After = await getRecordById(adminContext, 'crm-lead', p2.id)
    const winCount = [ra, rb].filter((r) => r.status === 200).length
    const validWinner = p2After.owner_id === S.salesA.employeeId || p2After.owner_id === S.salesB.employeeId
    c.check('双人并发抢领仅 1 人 HTTP 200 成功，另一方被拒且最终归属唯一正确', winCount === 1 && p2After.assignment === 'assigned' && validWinner, `statusA=${ra.status}, statusB=${rb.status}, codeB=${rb.json?.code || ra.json?.code}, finalOwner=${p2After.owner_id}`)
  })

  await runScenario('E2E-13', '员工协作申请与归属申诉 → 主管复核裁定通过/拒绝及协作关系落库', {
    uiCodes: ['UI-02-07'],
    mode: '跨角色 API 发起 + 主管 UI 裁定 + API 回读',
    fixturesUsed: [],
  }, async (c) => {
    // 员工发起协作申请（proposed_employee_id = 销售乙）
    const req1 = await apiOrThrow(saCtx, 'POST', '/api/v1/staff/collaboration-requests', {
      body: { customer_id: S.customerAId, proposed_employee_id: S.salesB.employeeId, role: 'collaborator', grants: ['view'], reason: '员工甲申请销售乙协助跟进客户（联调）' },
    })
    const req2 = await apiOrThrow(saCtx, 'POST', '/api/v1/staff/ownership-appeals', {
      body: { customer_id: S.customerAId, proposed_employee_id: S.salesB.employeeId, reason: '员工甲对当前归属提出申诉（联调）' },
    })
    c.check('P0-4 员工协作申请与归属申诉接口真实返回 review_id 且 state=pending', Boolean(req1.review_id && req1.state === 'pending' && req2.review_id), `r1=${req1.review_id}, r2=${req2.review_id}`)

    await mgrPage.goto('/crm/ownership', { waitUntil: 'networkidle' })
    await mgrPage.waitForTimeout(800)
    await shot(mgrPage, '26-ownership-review-pending.png')

    // 通过第一条：用搜索过滤行内文本定位
    await mgrPage.reload({ waitUntil: 'networkidle' })
    await mgrPage.waitForTimeout(500)
    const pendingTable = mgrPage.locator('[data-test="review-list-table"]')
    const targetRow1 = pendingTable.locator('tbody tr').filter({ hasText: req1.review_id.slice(0, 8) }).first()
    const targetByReason = pendingTable.locator('tbody tr').filter({ hasText: '员工甲申请销售乙协助跟进客户（联调）' }).first()
    const useRow1 = (await targetByReason.count()) > 0 ? targetByReason : targetRow1
    await useRow1.getByRole('button', { name: '裁定通过' }).click()
    await fillByTest(mgrPage, 'review-reason-input', '主管核实客户资源交叉，批准协作（不转移归属）')
    await clickByTest(mgrPage, 'submit-review-decision')
    await mgrPage.waitForTimeout(1200)

    // 第二条点击拒绝
    await mgrPage.reload({ waitUntil: 'networkidle' })
    await mgrPage.waitForTimeout(600)
    const pendingTable2 = mgrPage.locator('[data-test="review-list-table"]')
    const targetRow2 = pendingTable2.locator('tbody tr').filter({ hasText: '员工甲对当前归属提出申诉（联调）' }).first()
    if ((await targetRow2.getByRole('button', { name: '拒绝', exact: true }).count()) > 0) {
      await targetRow2.getByRole('button', { name: '拒绝', exact: true }).click()
      await fillByTest(mgrPage, 'review-reason-input', '原负责人跟进正常，驳回归属变更申请')
      await clickByTest(mgrPage, 'submit-review-decision')
      await mgrPage.waitForTimeout(1200)
    }

    const r1After = await getRecordById(adminContext, 'crm-review', req1.review_id)
    const r2After = await getRecordById(adminContext, 'crm-review', req2.review_id)
    const collabs = (await listAll(adminContext, 'crm-collaborator')).filter((x) => x.customer_id === S.customerAId && x.employee_id === S.salesB.employeeId)
    const customerAAfter = await getRecordById(adminContext, 'crm-customer', S.customerAId)
    c.check('裁定通过后复核终态 approved 且 crm_collaborator 写入协作关系', r1After.state === 'approved' && collabs.length >= 1, `r1=${r1After.state}, collabRows=${collabs.length}`)
    c.check('归属申诉被拒绝后终态 rejected 且客户负责人未被改动', r2After.state === 'rejected' && customerAAfter.owner_id === S.salesA.employeeId, `r2=${r2After.state}, owner=${customerAAfter.owner_id}`)

    // 终态行在 UI 隐藏裁定按钮
    await mgrPage.reload({ waitUntil: 'networkidle' })
    await mgrPage.locator('.el-select').filter({ hasText: '待裁定' }).first().locator('.el-select__wrapper').click().catch(() => {})
    await shot(mgrPage, '27-ownership-review-after-decision.png')
  })

  await runScenario('E2E-14', '商机看板新建、推进阶段确认抽屉落库、手工赢单 02_016_WON 拒绝与暂停激活', {
    uiCodes: ['UI-02-10', 'API-02-015', 'API-02-016'],
    mode: 'UI 新建与推进 + API 禁赢单校验',
    fixturesUsed: ['流程/阶段已由 setupCrmActors 通过真实 HTTP 创建（无 SQL 夹具）'],
  }, async (c) => {
    await saPage.goto('/crm/opportunities', { waitUntil: 'networkidle' })
    await clickByTest(saPage, 'create-opp-btn')
    const dlg = saPage.locator('[data-test="create-opp-dialog"]')
    await selectOption(saPage, dlg, '[data-test="opp-customer-select"]', S.customerAName)
    await fillByTest(dlg, 'opp-name-input', `联调CRM采购商机-${S.rs}`)
    await fillByTest(dlg, 'opp-expected-input', '120000.00')
    if ((await dlg.locator('input[data-test="opp-stage-id-input"]').count()) > 0) {
      await fillByTest(dlg, 'opp-stage-id-input', S.stageS1Id)
    } else {
      await selectOption(saPage, dlg, '[data-test="opp-stage-select"]', '初步沟通')
    }
    await clickByTest(dlg, 'submit-opp-btn')
    await saPage.waitForTimeout(1300)

    const opps = (await listAll(saCtx, 'crm-opportunity')).filter((o) => o.name === `联调CRM采购商机-${S.rs}`)
    const opp = opps[0]
    c.check('UI 新建商机成功落库 open（阶段 S1）', Boolean(opp && opp.state === 'open'), `opp=${JSON.stringify(opp && { id: opp.id, state: opp.state })}`)
    if (!opp) throw new Error('商机未创建')
    S.oppAId = opp.id

    await saPage.reload({ waitUntil: 'networkidle' })
    await saPage.waitForTimeout(500)
    const card = saPage.locator(`[data-test="opp-card-${opp.id}"]`)
    await card.getByRole('button', { name: '推进阶段' }).click()
    const sdlg = saPage.locator('[data-test="stage-advance-drawer"]')
    await sdlg.waitFor({ state: 'visible' })
    if ((await sdlg.locator('input[data-test="stage-target-id-input"]').count()) > 0) {
      await fillByTest(sdlg, 'stage-target-id-input', S.stageS2Id)
    }
    await fillByTest(sdlg, 'stage-reason-input', '初步沟通完成，方案与报价已发送客户')
    await clickByTest(sdlg, 'submit-stage-btn')
    // 条件轮询服务端阶段变更（替代固定 sleep 赌时序）；若抽屉未关且有错误则抛出抽屉错误文本便于诊断
    let oppAfter = null
    for (let i = 0; i < 40; i += 1) {
      const cand = await getRecordById(saCtx, 'crm-opportunity', opp.id)
      if (cand.stage_id === S.stageS2Id) { oppAfter = cand; break }
      const errEl = sdlg.locator('.field-error-msg')
      if ((await sdlg.isVisible().catch(() => false)) && (await errEl.count()) && (await errEl.first().innerText().catch(() => '')).trim()) {
        throw new Error(`推进阶段抽屉报错：${(await errEl.first().innerText()).trim()}`)
      }
      await saPage.waitForTimeout(200)
    }
    oppAfter = oppAfter || (await getRecordById(saCtx, 'crm-opportunity', opp.id))
    c.check('UI 推进阶段确认抽屉提交后商机阶段切换到「方案报价」', oppAfter.stage_id === S.stageS2Id, `stage_id=${oppAfter.stage_id}, expected=${S.stageS2Id}`)

    // 手工赢单拒绝
    const wonAttempt = await api(saCtx, 'POST', `/api/v1/staff/opportunities/${opp.id}/stage`, {
      version: oppAfter.row_version,
      body: { stage_id: S.stageWonId, evidence_ids: [], reason: '测试手工确认成交' },
    })
    c.check('手工推进 won 结局被服务端拒绝（02_016_WON）且阶段不变', wonAttempt.status >= 400 && wonAttempt.status < 500 && wonAttempt.json?.code === '02_016_WON', `HTTP=${wonAttempt.status}（后端 state_conflict 用 422 承载 02_016_WON）, code=${wonAttempt.json?.code}`)

    // 暂停 -> 激活
    await apiOrThrow(saCtx, 'POST', `/api/v1/staff/actions/crm-opportunity/${opp.id}/sm0223-1-a01`, { body: { reason: '计划恢复日期：2026-12-30；客户内部预算复核暂停' } })
    const pausedRow = await getRecordById(saCtx, 'crm-opportunity', opp.id)
    await apiOrThrow(saCtx, 'POST', `/api/v1/staff/actions/crm-opportunity/${opp.id}/sm0223-1-a02`, { body: { reason: '客户预算确认通过，恢复推进' } })
    const resumedRow = await getRecordById(saCtx, 'crm-opportunity', opp.id)
    c.check('商机暂停 open→paused 与激活 paused→open 状态机正常', pausedRow.state === 'paused' && resumedRow.state === 'open')
    await saPage.reload({ waitUntil: 'networkidle' })
    await shot(saPage, '28-opportunity-kanban.png')
  })

  await runScenario('E2E-15', '报价十进制编制与免审出具、新版本替代、投递到绑定成员与客户成员夹具准备', {
    uiCodes: ['UI-02-12'],
    mode: 'UI 编制与出具 + API 替代 + UI 投递 + 客户成员 SQL 夹具',
    fixturesUsed: ['iam_account/iam_member/iam_binding（客户成员绑定夹具，因无成员绑定 HTTP 接口）'],
  }, async (c) => {
    await saPage.goto('/crm/quotes', { waitUntil: 'networkidle' })
    await clickByTest(saPage, 'create-quote-btn')
    const ed = saPage.locator('[data-test="quote-editor-drawer"]')
    await selectOption(saPage, ed, '[data-test="quote-editor-opp"]', `联调CRM采购商机-${S.rs}`)
    const r0 = ed.locator('.el-table__body tr').nth(0)
    await r0.locator('td').nth(2).locator('input').fill('CRM 软件许可')
    await r0.locator('td').nth(4).locator('input').fill('2')
    await r0.locator('td').nth(5).locator('input').fill('5000.00')
    await r0.locator('td').nth(6).locator('input').fill('13')

    await clickByTest(ed, 'add-quote-line')
    const r1 = ed.locator('.el-table__body tr').nth(1)
    await r1.locator('td').nth(2).locator('input').fill('实施服务包')
    await r1.locator('td').nth(4).locator('input').fill('1')
    await r1.locator('td').nth(5).locator('input').fill('3000.00')
    await r1.locator('td').nth(6).locator('input').fill('6')
    await ed.locator('.quote-summary-bar input').fill('200.00')
    await saPage.waitForTimeout(300)
    const previewText = await ed.locator('[data-test="quote-preview-totals"]').innerText()
    // 含税模式：subtotal=13000，优惠 200，total=12800
    c.check('含税十进制精确预览总额 = ¥12,800.00（无浮点误差）', previewText.includes('¥12,800.00'), previewText.replace(/\n/g, ' | '))

    await clickByTest(ed, 'submit-quote-editor')
    await ed.locator('[data-test="quote-server-receipt"]').waitFor({ state: 'visible', timeout: 12000 })
    const receiptText = await ed.locator('[data-test="quote-server-receipt"]').innerText()
    c.check('服务端回执与回读 total 与精确预览一致（¥12,800.00）', receiptText.includes('12,800.00'), receiptText.replace(/\n/g, ' | '))
    await shot(saPage, '29-quote-editor-server-receipt.png')

    await ed.getByRole('button', { name: '打开该报价进行出具 / 投递' }).click()
    const detail = saPage.locator('[data-test="quote-detail-drawer"]')
    await detail.waitFor({ state: 'visible' })
    await detail.getByRole('button', { name: '直接出具（免审）' }).first().click()
    const actDlg = saPage.locator('.el-dialog:visible').last()
    await actDlg.getByRole('button', { name: '确认提交' }).click()
    await saPage.waitForTimeout(1200)

    const qs = (await listAll(saCtx, 'crm-quote')).sort((a, b) => Number(b.revision) - Number(a.revision))
    const q1 = qs.find((q) => q.opportunity_id === S.oppAId && q.status === 'active')
    c.check('草稿报价免审直接出具后 status=active 且 current_flag=true', Boolean(q1 && q1.current_flag === true), `q1=${JSON.stringify(q1 && { id: q1.id, status: q1.status, total: q1.total })}`)
    if (!q1) throw new Error('报价未出具成功')

    // 创建联系人（接收人 + 非接收人）
    const recvContact = await apiOrThrow(adminContext, 'POST', `/api/v1/staff/customers/${S.customerAId}/contacts`, {
      body: { name: '王总报价接收人', methods: [{ kind: 'mobile', value: genPhone('137') }], roles: ['decision_maker'], main_flag: true },
    })
    const otherContact = await apiOrThrow(adminContext, 'POST', `/api/v1/staff/customers/${S.customerAId}/contacts`, {
      body: { name: '李经理非接收人', methods: [{ kind: 'mobile', value: genPhone('188') }], roles: ['finance'], main_flag: false },
    })
    S.recvContactId = recvContact.contact_id
    S.otherContactId = otherContact.contact_id

    // 创建并出具 V2 替代 V1（验证 current_flag 排他）
    const oppFresh = await getRecordById(saCtx, 'crm-opportunity', S.oppAId)
    const q2 = await apiOrThrow(saCtx, 'POST', `/api/v1/staff/opportunities/${S.oppAId}/quotes`, {
      version: oppFresh.row_version,
      body: {
        prior_id: q1.id,
        valid_until: new Date(Date.now() + 14 * 86400000).toISOString().slice(0, 10),
        tax_included: true,
        discount: '0',
        lines: [{ title: 'CRM 软件许可（V2 增强包）', unit: '套', qty: '1', unit_price: '26000.00', tax_rate: '0.13' }],
        terms: { license: '企业私有化授权', payment: '签约后付款', delivery: '远程实施交付', scope: 'CRM 标准模块' },
      },
    })
    const q2Id = q2.quote_id
    const q2row = await getRecordById(saCtx, 'crm-quote', q2Id)
    await apiOrThrow(saCtx, 'POST', `/api/v1/staff/actions/crm-quote/${q2Id}/sm0228-1-a02`, { body: { reason: 'V2 直接出具并替代旧当前版' } })
    const q1After = await getRecordById(saCtx, 'crm-quote', q1.id)
    const q2After = await getRecordById(saCtx, 'crm-quote', q2Id)
    S.quoteV1Id = q1.id
    S.quoteV2Id = q2Id
    S.quoteV2Total = q2After.total
    c.check('出具 V2 后同商机 current_flag 排他切换（V1 取消当前、V2 为当前 active）', q1After.current_flag === false && q2After.current_flag === true && q2After.status === 'active', `q1.current=${q1After.current_flag}, q2.current=${q2After.current_flag}`)

    // 客户成员 SQL 夹具（contact_id 绑定到接收人/非接收人）
    fixtures.push({ type: 'iam_account + iam_member + iam_binding（客户成员绑定）', reason: '报价投递强制匹配 iam_member(contact_id, customer_id, state=active)，而后端未提供创建客户成员的 HTTP 接口（模块 09 G07 顺延），按 PRODUCT §1.3 用 SQL 夹具准备绑定关系' })
    // member_role：custRecv 显式为企业管理员(admin)，custOther 为普通成员(member)（对齐 484013b 0009 member_role 权限口径）
    S.custRecv = await actors.createCustomerMember('b2crecv', S.customerAId, S.recvContactId, '王总报价接收人', 'admin')
    S.custOther = await actors.createCustomerMember('b2cother', S.customerAId, S.otherContactId, '李经理非接收人', 'member')

    // UI 投递 V2 给接收人联系人
    await saPage.goto(`/crm/quotes?focus=${S.quoteV2Id}`, { waitUntil: 'networkidle' })
    await saPage.waitForTimeout(800)
    await clickByTest(saPage, 'open-deliver-btn')
    const ddlg = saPage.locator('[data-test="deliver-dialog"]')
    const selLoc = ddlg.locator('[data-test="deliver-contact-select"] .el-select__wrapper')
    if ((await selLoc.count()) > 0) {
      await selLoc.click()
      await saPage.waitForTimeout(250)
      const opt = saPage.locator('.el-select-dropdown:visible .el-select-dropdown__item').filter({ hasText: '王总' }).first()
      if ((await opt.count()) > 0) await opt.click()
      else {
        await ddlg.locator('[data-test="deliver-contact-select"] input').first().fill(S.recvContactId)
        await saPage.keyboard.press('Enter')
      }
    }
    await clickByTest(ddlg, 'submit-deliver-btn')
    await ddlg.locator('[data-test="deliver-success-receipt"]').waitFor({ state: 'visible', timeout: 10000 })
    const delText = await ddlg.locator('[data-test="deliver-success-receipt"]').innerText()
    const m = /delivery_id：\s*([0-9a-f-]{36})/i.exec(delText)
    S.deliveryId = m ? m[1] : null
    c.check('UI 投递 V2 成功返回真实 delivery_id（不返回明文访问令牌）', Boolean(S.deliveryId) && !delText.includes('token='), delText.replace(/\n/g, ' | '))
    await shot(saPage, '30-quote-delivery-success.png')
  })
}
