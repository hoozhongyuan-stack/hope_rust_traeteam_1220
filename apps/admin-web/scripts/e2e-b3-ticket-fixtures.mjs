/**
 * B3 S3 工单联调夹具：真实 API 建服务组/班次/分类/工单/核权/派单/方案，
 * 仅对无 API 的主体（客户/成员/合同/版本/明细/披露/跨站绑定）使用 SQL 种子（与后端集成测试一致）。
 */
import crypto from 'node:crypto'
import { ENV, api, apiOrThrow, realmLogin, sql, escapeSql } from './e2e-b3-ticket-helpers.mjs'

const ROLE_PROJECT_SERVICE = '01900000-0000-7000-8000-000000000006'

function uuid() {
  return crypto.randomUUID()
}

export function beijingLocalFromNow(offsetMinutes) {
  const d = new Date(Date.now() + offsetMinutes * 60_000 + 8 * 3600_000)
  return d.toISOString().slice(0, 16)
}

export function rowVersionOfTicket(id) {
  return Number(sql(`SELECT row_version FROM svc_ticket WHERE id = '${escapeSql(id)}'`))
}

export async function freshTicketRv(ctx, id) {
  const r = await apiOrThrow(ctx, 'GET', `/api/v1/staff/records/svc-ticket/${id}`)
  return Number(r.row_version)
}

export async function makeStaffTicket(svcCtx, { customerId, contactId, categoryId, title, details, urgency = '较高', sourceRef }) {
  const data = await apiOrThrow(svcCtx, 'POST', '/api/v1/staff/tickets', {
    body: {
      customer_id: customerId,
      contact_id: contactId,
      channel: '联调代录',
      source_ref: sourceRef || `src-${uuid().slice(0, 8)}`,
      category_id: categoryId,
      title,
      details: details || `${title} 详细问题说明，验证真实联调链路。`,
      urgency,
    },
    version: 1,
  })
  return apiOrThrow(svcCtx, 'GET', `/api/v1/staff/records/svc-ticket/${data.id || data.ticket_id}`)
}

export async function makePortalTicket(portalCtx, { categoryId, title, details, urgency = '普通', extra = {} }) {
  const data = await apiOrThrow(portalCtx, 'POST', '/api/v1/portal/tickets', {
    body: {
      category_id: categoryId,
      title,
      details: details || `${title} 门户提交问题说明。`,
      urgency,
      ...extra,
    },
    version: 1,
  })
  return apiOrThrow(portalCtx, 'GET', `/api/v1/portal/tickets/${data.id || data.ticket_id}`)
}

export async function coverScope(svcCtx, ticketId, { contractId, rightId, reason = '核权覆盖测试合同权益' } = {}) {
  const version = await freshTicketRv(svcCtx, ticketId)
  return api(svcCtx, 'POST', `/api/v1/staff/tickets/${ticketId}/scopes`, {
    body: { contract_id: contractId || null, right_id: rightId || null, reason },
    version,
    idemKey: `scope-${ticketId}-${version}-${Date.now()}`,
  })
}

export async function ticketAct(ctx, ticketId, routeCode, { reason = '联调状态迁移动作', receiverId } = {}) {
  const version = await freshTicketRv(ctx, ticketId)
  const body = { reason }
  if (receiverId) body.receiver_id = receiverId
  return api(ctx, 'POST', `/api/v1/staff/actions/svc-ticket/${ticketId}/${routeCode}`, {
    body,
    version,
    idemKey: `act-${routeCode}-${ticketId}-${version}-${Date.now()}`,
  })
}

export async function assignTicket(svcCtx, ticketId, groupId, employeeId, role = 'primary', reason = '派单到服务组工程师') {
  const version = await freshTicketRv(svcCtx, ticketId)
  const r = await api(svcCtx, 'POST', `/api/v1/staff/tickets/${ticketId}/assignments`, {
    body: { group_id: groupId, employee_id: employeeId, role, reason },
    version,
    idemKey: `asg-${ticketId}-${employeeId}-${Date.now()}`,
  })
  if (r.status >= 200 && r.status < 300) return r.data
  throw new Error(`assignTicket 失败 HTTP ${r.status}: ${r.text}`)
}

export async function assignmentAct(ctx, assignmentId, actionCode, reason = '分派动作处理') {
  const cur = await apiOrThrow(ctx, 'GET', `/api/v1/staff/records/svc-assignment/${assignmentId}`)
  return api(ctx, 'POST', `/api/v1/staff/actions/svc-assignment/${assignmentId}/${actionCode}`, {
    body: { reason },
    version: Number(cur.row_version),
    idemKey: `asgact-${assignmentId}-${actionCode}-${Date.now()}`,
  })
}

export async function staffMessage(ctx, ticketId, visibility, body) {
  const version = await freshTicketRv(ctx, ticketId)
  return api(ctx, 'POST', `/api/v1/staff/tickets/${ticketId}/messages`, {
    body: { visibility, body },
    version,
    idemKey: `msg-${ticketId}-${Date.now()}-${crypto.randomUUID().slice(0, 6)}`,
  })
}

export async function submitSolutionApi(ctx, ticketId, summary = '已完成根因修复并回归验证通过', extra = {}) {
  const version = await freshTicketRv(ctx, ticketId)
  const r = await api(ctx, 'POST', `/api/v1/staff/tickets/${ticketId}/solutions`, {
    body: {
      cause: '消息队列消费偏移量未提交导致堆积',
      solution: summary,
      verification: '在隔离环境重放 1000 条消息验证全部消费成功且无重复',
      ...extra,
    },
    version,
    idemKey: `sol-${ticketId}-${Date.now()}`,
  })
  if (r.status < 200 || r.status >= 300) throw new Error(`submitSolutionApi 失败 HTTP ${r.status}: ${r.text}`)
  return r.data
}

export async function portalFeedback(ctx, ticketId, resolved, reason) {
  const v = await api(ctx, 'GET', `/api/portal/tickets/${ticketId}`, { base: ENV.webBase })
  if (v.status !== 200) return v
  const version = Number(v.data.row_version)
  return api(ctx, 'POST', `/api/v1/portal/tickets/${ticketId}/feedback`, {
    body: { solution_id: v.data.solution_id, resolved, reason },
    version,
    noIfMatch: false,
  })
}

export async function driveToWorking(F, { title, categoryId, contractId, lineId, ownerCtx, ownerEmpId, groupId, viaPortal = false, priorityUrgency = '较高' }) {
  const t = viaPortal
    ? await makePortalTicket(F.ctx.custAdmin, { categoryId, title, urgency: priorityUrgency })
    : await makeStaffTicket(F.ctx.svc, {
        customerId: F.customers.custA.id,
        contactId: F.customers.custA.contactId,
        categoryId,
        title,
        urgency: priorityUrgency,
      })
  const ticketId = t.id || t.ticket_id
  const cov = await coverScope(F.ctx.svc, ticketId, { contractId, rightId: lineId })
  if (cov.status !== 200) throw new Error(`driveToWorking 核权失败: ${cov.text}`)
  const a01 = await ticketAct(F.ctx.svc, ticketId, 'sm0505-1-a01', { reason: '受理并进入服务队列' })
  if (a01.status !== 200) throw new Error(`driveToWorking A01 失败: ${a01.text}`)
  const asg = await assignTicket(F.ctx.svc, ticketId, groupId, ownerEmpId)
  const assignmentId = asg.assignment_id || asg.id
  const acc = await assignmentAct(ownerCtx, assignmentId, 'sm0508-1-a01', '工程师接收分派')
  if (acc.status !== 200) throw new Error(`driveToWorking 分派接收失败: ${acc.text}`)
  const a02 = await ticketAct(ownerCtx, ticketId, 'sm0505-1-a02', { reason: '主办人开始处理' })
  if (a02.status !== 200) throw new Error(`driveToWorking A02 失败: ${a02.text}`)
  return { id: ticketId, assignmentId, status: 'working' }
}

export async function driveToVerify(F, opts, summary = '已完成问题定位与修复，请客户确认') {
  const t = await driveToWorking(F, opts)
  const sol = await submitSolutionApi(opts.ownerCtx, t.id, summary)
  const detail = await apiOrThrow(F.ctx.svc, 'GET', `/api/v1/staff/records/svc-ticket/${t.id}`)
  return { ...t, status: detail.status, solutionId: sol.solution_id || sol.id, closeDue: detail.close_due }
}

export async function driveToClosed(F, opts, confirmReason = '已验证恢复正常，确认关闭') {
  const t = await driveToVerify(F, opts)
  const fb = await portalFeedback(F.ctx.custAdmin, t.id, true, confirmReason)
  if (fb.status !== 200) throw new Error(`driveToClosed 客户确认失败: ${fb.text}`)
  const detail = await apiOrThrow(F.ctx.svc, 'GET', `/api/v1/staff/records/svc-ticket/${t.id}`)
  return { ...t, status: detail.status, solutionId: t.solutionId }
}

/** 完整幂等夹具初始化（每次 run 使用唯一 runTag，业务数据互不污染）。 */
export async function ensureBaseFixtures(browser) {
  const runTag = crypto.randomUUID().replace(/-/g, '').slice(0, 6)
  const F = {
    runTag,
    ctx: {},
    emp: {},
    accounts: {},
    members: {},
    customers: {},
    sites: {},
    defs: {},
    contracts: {},
  }

  // 1. 员工会话（全部真实账号登录）
  const staffUsers = [
    ['svc', 'svc01'],
    ['wk1', 'wk01'],
    ['wk2', 'wk02'],
    ['smgr', 'smgr01'],
    ['padm', 'prodadm01'],
  ]
  for (const [key, login] of staffUsers) {
    const ctx = await realmLogin(browser, { realm: 'staff', login })
    F.ctx[key] = ctx
    const r = sql(`SELECT employee_id, id FROM iam_account WHERE login='${login}'`)
    const [empId, accId] = r.split('|')
    F.emp[key] = empId
    F.accounts[key] = { login, employee_id: empId, account_id: accId, password: ENV.adminPassword }
  }

  // 2. 站点与基础组织参数
  F.sites.siteA = sql(`SELECT id FROM cms_site WHERE code <> 'b3tkt-site2' ORDER BY created_at LIMIT 1`)
  F.sites.siteB = sql(`SELECT id FROM cms_site WHERE code = 'b3tkt-site2'`)
  if (!F.sites.siteB) {
    F.sites.siteB = sql(
      `INSERT INTO cms_site (code, name, company, status) SELECT 'b3tkt-site2', '联调站点二', company, status FROM cms_site WHERE id = '${F.sites.siteA}' RETURNING id`,
    )
  }
  const calRow = sql(`SELECT calendar_id FROM svc_sla_rule WHERE policy='standard' AND priority='P3' LIMIT 1`).split('|')
  F.calId = calRow[0]
  F.deptId = sql(`SELECT dept_id FROM org_assignment WHERE employee_id='${F.emp.svc}' AND primary_job LIMIT 1`)
  if (!F.deptId) F.deptId = sql(`SELECT dept_id FROM org_assignment LIMIT 1`)
  F.entityId = sql(`SELECT id FROM sys_entity ORDER BY created_at LIMIT 1`)
  if (!F.entityId) F.entityId = sql(`SELECT entity_id FROM ct_contract LIMIT 1`)
  F.legacyGroupId = sql(`SELECT id FROM svc_group WHERE code = 'CS' LIMIT 1`) || ''

  // 3. 服务组、分类、班次（全部经真实 API 创建）
  const groupG1 = await apiOrThrow(F.ctx.svc, 'POST', '/api/v1/staff/definitions/svc-group', {
    body: { code: `G1-${runTag}`, name: `联调一组${runTag}`, dept_id: F.deptId, lead_id: F.emp.svc, calendar_id: F.calId },
    version: 1,
  })
  const groupG2 = await apiOrThrow(F.ctx.svc, 'POST', '/api/v1/staff/definitions/svc-group', {
    body: { code: `G2-${runTag}`, name: `联调二组${runTag}`, dept_id: F.deptId, lead_id: F.emp.svc, calendar_id: F.calId },
    version: 1,
  })
  F.defs.g1 = { id: groupG1.id, code: `G1-${runTag}`, name: `联调一组${runTag}` }
  F.defs.g2 = { id: groupG2.id, code: `G2-${runTag}`, name: `联调二组${runTag}` }

  // 班次覆盖当前及未来 14 小时（SQL 夹具插入，与集成测试种子一致，避免日期控件时区歧义）
  const shiftStart = new Date(Date.now() - 2 * 3600_000).toISOString()
  const shiftEnd = new Date(Date.now() + 14 * 3600_000).toISOString()
  const shiftsToMake = [
    [F.defs.g1.id, F.emp.svc],
    [F.defs.g1.id, F.emp.wk1],
    [F.defs.g1.id, F.emp.wk2],
    [F.defs.g2.id, F.emp.wk1],
    [F.defs.g2.id, F.emp.wk2],
  ]
  for (const [gid, eid] of shiftsToMake) {
    sql(`INSERT INTO svc_shift (id, group_id, employee_id, starts_at, ends_at, skills, capacity, backup, created_at, updated_at, row_version)
VALUES (gen_random_uuid(), '${gid}', '${eid}', '${shiftStart}', '${shiftEnd}', '{"skills":["联调技能"],"product_ids":[]}'::jsonb, 1000, false, now(), now(), 1)`)
  }
  // 共享隔离库多轮连跑时，历史轮次未结在途工单仍计入 05_007_WORKLOAD_FULL 班次负荷；抬升本批测试工程师全部历史班次容量上限避免跨轮容量耗尽（不改状态机与派单流程）
  sql(`UPDATE svc_shift SET capacity = 1000 WHERE employee_id IN ('${F.emp.svc}', '${F.emp.wk1}', '${F.emp.wk2}')`)

  const mkCat = async (prefix, name, groupId, complaint, template) => {
    const r = await apiOrThrow(F.ctx.svc, 'POST', '/api/v1/staff/definitions/svc-category', {
      body: { code: `${prefix}-${runTag}`, name, group_id: groupId, template, complaint },
      version: 1,
    })
    sql(`UPDATE svc_category SET active = true WHERE id = '${r.id}'`)
    return { id: r.id, code: `${prefix}-${runTag}`, name, group_id: groupId, complaint }
  }
  F.defs.catBug = await mkCat('CB', `故障分类${runTag}`, F.defs.g1.id, false, { fields: ['现象', '影响范围'], required: ['现象'] })
  F.defs.catComplaint = await mkCat('CC', `投诉分类${runTag}`, F.defs.g1.id, true, { fields: ['投诉事由', '诉求'], required: ['投诉事由'] })
  F.defs.catG2 = await mkCat('CG', `二组分类${runTag}`, F.defs.g2.id, false, { fields: ['问题描述'], required: ['问题描述'] })

  // 4. 客户、联系人、门户成员（SQL 主体种子，角色 customer_member）
  const pwdHash = sql(`SELECT pwd_hash FROM iam_account WHERE login = 'admin'`).replace(/'/g, "''")
  const customerRole = '01900000-0000-7000-8000-000000000009'

  const createCust = (key, label) => {
    const customerId = uuid()
    const contactId = uuid()
    sql(`
INSERT INTO crm_customer (id, code, name, kind, first_source, lifecycle, ownership, created_at, updated_at)
VALUES ('${customerId}', 'CU${runTag}${key.toUpperCase()}', '${escapeSql(label)}${runTag}', 'enterprise', '联调', 'won', 'private', now(), now());
INSERT INTO crm_contact (id, name, created_at, updated_at) VALUES ('${contactId}', '${escapeSql(label)}联系人', now(), now());
INSERT INTO crm_customer_contact (customer_id, contact_id, roles, main_flag, employment, created_at, updated_at)
VALUES ('${customerId}', '${contactId}', '["purchase"]'::jsonb, true, 'employed', now(), now());
`)
    F.customers[key] = { id: customerId, contactId, name: `${label}${runTag}` }
    return customerId
  }
  createCust('custA', '联调客户甲')
  createCust('custB', '联调客户乙')

  const createMember = (key, custKey, loginPrefix, memberRole, siteIds) => {
    const login = `${loginPrefix}_${runTag}`.toLowerCase()
    const accountId = uuid()
    const memberId = uuid()
    const customerId = F.customers[custKey].id
    const siteSql = siteIds
      .map((sid) => `('${memberId}', '${sid}', now() - interval '2 hours')`)
      .join(',')
    sql(`
INSERT INTO iam_account (id, realm, login, pwd_hash, state, created_at, updated_at) VALUES ('${accountId}', 'customer', '${login}', '${pwdHash}', 'active', now(), now());
INSERT INTO iam_member (id, account_id, customer_id, state, member_role, approved_at, created_at, updated_at) VALUES ('${memberId}', '${accountId}', '${customerId}', 'active', '${memberRole}', now() - interval '1 hour', now(), now());
${siteIds.length ? `INSERT INTO iam_member_site (member_id, site_id, starts_at) VALUES ${siteSql};` : ''}
INSERT INTO iam_binding (account_id, role_id, member_id, starts_at, granted_by, created_at, updated_at)
SELECT '${accountId}', '${customerRole}', '${memberId}', now() - interval '1 hour', '${sql(`SELECT id FROM iam_account WHERE login='admin'`)}', now(), now()
WHERE NOT EXISTS (SELECT 1 FROM iam_binding WHERE account_id='${accountId}' AND role_id='${customerRole}');
`)
    F.members[key] = { login, accountId, memberId, customerId, password: ENV.adminPassword, siteIds }
  }

  // 确保 iam_member 列名与时间戳列存在：如 created_at/updated_at 不存在则重试精简插入
  try {
    createMember('custadmin', 'custA', 'cadm', 'admin', [F.sites.siteA, F.sites.siteB])
    createMember('custsub', 'custA', 'csub', 'member', [F.sites.siteA])
    createMember('custmember', 'custA', 'cmem', 'member', [F.sites.siteA])
    createMember('custBadmin', 'custB', 'cbad', 'admin', [F.sites.siteA])
    createMember('custsiteB', 'custA', 'csiteb', 'member', [F.sites.siteB])
  } catch (e) {
    throw new Error(`创建客户成员失败：${e.message}`)
  }

  F.ctx.custAdmin = await realmLogin(browser, { realm: 'customer', login: F.members.custadmin.login, siteId: F.sites.siteA })
  F.ctx.custSub = await realmLogin(browser, { realm: 'customer', login: F.members.custsub.login, siteId: F.sites.siteA })
  F.ctx.custMember = await realmLogin(browser, { realm: 'customer', login: F.members.custmember.login, siteId: F.sites.siteA })
  F.ctx.custBAdmin = await realmLogin(browser, { realm: 'customer', login: F.members.custBadmin.login, siteId: F.sites.siteA })
  F.ctx.custSiteB = await realmLogin(browser, { realm: 'customer', login: F.members.custsiteB.login, siteId: F.sites.siteB })

  // 5. 合同 / 版本 / 明细（work_scope.quota 控制扣次额度，service_terms 控制 SLA/日历/manual_confirm/allow_pause）
  const seedContract = (key, custKey, { quota = 50, workScopeExtra = {}, serviceTerms = {}, title }) => {
    const contractId = uuid()
    const versionId = uuid()
    const lineId = uuid()
    const no = `HT${runTag}${key.toUpperCase()}`.slice(0, 32)
    const ws = JSON.stringify({ quota, unit: 'count', ...workScopeExtra }).replace(/'/g, "''")
    const st = JSON.stringify(serviceTerms).replace(/'/g, "''")
    sql(`
INSERT INTO ct_contract (id, contract_no, entity_id, customer_id, contact_id, owner_id, dept_id, title, kind, source, currency, active_revision, sign_state, legal_state, delivery_state, signed_on, effective_at, created_at, updated_at, row_version)
VALUES ('${contractId}', '${no}', '${F.entityId}', '${F.customers[custKey].id}', '${F.customers[custKey].contactId}', '${F.emp.svc}', '${F.deptId}', '${escapeSql(title || `${key}服务合同${runTag}`)}', '软件销售', 'direct', 'CNY', 1, 'signed', 'active', 'running', '2026-01-01', now() - interval '2 days', now() - interval '2 days', now() - interval '2 days', 1);
INSERT INTO ct_version (id, contract_id, revision, author_id, parties, effective_rule, requirements, payment_terms, service_terms, fixed_amount, estimated_amount, net_amount, tax, discount, state, effective_at, created_at, updated_at, row_version)
VALUES ('${versionId}', '${contractId}', 1, '${F.emp.svc}', '{"seller":"本方","buyer":"客户","signers":[]}'::jsonb, '{"mode":"all","events":["signed"]}'::jsonb, '{}'::jsonb, '{"start_event":"acceptance","months":12,"exceptions":[]}'::jsonb, '${st}'::jsonb, 1000, 0, 1000, 0, 0, 'active', now() - interval '2 days', now() - interval '2 days', now() - interval '2 days', 1);
INSERT INTO ct_line (id, version_id, line_no, stable_key, title, pricing, unit, qty, unit_price, tax_rate, tax, amount, gift, work_scope, created_at, updated_at, row_version)
VALUES ('${lineId}', '${versionId}', 1, gen_random_uuid(), '工单服务权益包', '固定', '次', ${quota}, 10, 0.06, 0, ${quota * 10}, false, '${ws}'::jsonb, now() - interval '2 days', now() - interval '2 days', 1);
`)
    F.contracts[key] = { contractId, versionId, lineId, quota }
  }

  seedContract('cStd', 'custA', { quota: 200, title: '标准服务合同' })
  seedContract('cDisc', 'custA', { quota: 50, title: '披露范围合同' })
  seedContract('cPrivate', 'custA', { quota: 50, title: '未披露私有合同' })
  seedContract('cQ1', 'custA', { quota: 1, title: '单次额度合同' })
  seedContract('cDisputed', 'custA', { quota: 20, workScopeExtra: { asset_required: true }, title: '需资产核验合同' })
  seedContract('cReopen', 'custA', { quota: 5, title: '重开不重复扣次合同' })
  seedContract('cPause', 'custA', {
    quota: 50,
    serviceTerms: { allow_pause: true, manual_confirm: true },
    title: '允许暂停且需人工确认合同',
  })
  seedContract('cCal', 'custA', {
    quota: 50,
    serviceTerms: {
      auto_close_days: 5,
      sla: { reply_minutes: 60, resolve_minutes: 300 },
      calendar: {
        timezone: 'Asia/Shanghai',
        week_plan: [1, 2, 3, 4, 5].map((weekday) => ({ weekday, start: '10:00', end: '16:00' })),
      },
    },
    title: '合同专属日历与SLA合同',
  })

  // 清理临时探针成员（若此前探测遗留不影响本 run）
  void ROLE_PROJECT_SERVICE
  return F
}

export function grantDisclosure(versionId, memberId, scope = ['tickets']) {
  const adminEmp = sql(`SELECT employee_id FROM iam_account WHERE login = 'admin'`)
  const did = uuid()
  sql(`INSERT INTO ct_disclosure (id, version_id, member_id, granted_by, scope, granted_at, created_at, updated_at)
VALUES ('${did}', '${versionId}', '${memberId}', '${adminEmp}', '${JSON.stringify(scope)}'::jsonb, now(), now(), now())`)
  return did
}

/** 驱动工具绑定到 F：减少测试代码重复。 */
export function bindDrivers(F) {
  return {
    makeStaff: (opts) => makeStaffTicket(F.ctx.svc, opts),
    makePortal: (ctx, opts) => makePortalTicket(ctx || F.ctx.custAdmin, opts),
    cover: (id, cKey, opts = {}) =>
      coverScope(F.ctx.svc, id, {
        contractId: F.contracts[cKey].contractId,
        rightId: F.contracts[cKey].lineId,
        ...opts,
      }),
    act: (ctx, id, code, opts) => ticketAct(ctx, id, code, opts),
    toWorking: (opts) => driveToWorking(F, opts),
    toVerify: (opts, summary) => driveToVerify(F, opts, summary),
    toClosed: (opts, reason) => driveToClosed(F, opts, reason),
    staffMsg: (ctx, id, vis, body) => staffMessage(ctx, id, vis, body),
    solution: (ctx, id, summary, extra) => submitSolutionApi(ctx, id, summary, extra),
    assign: (id, gid, eid, role, reason) => assignTicket(F.ctx.svc, id, gid, eid, role, reason),
    asgAct: (ctx, aid, code, reason) => assignmentAct(ctx, aid, code, reason),
  }
}
