import { apiRequest, ApiClientError } from '@/lib/http'
import { asRow, asRows, str, type Row } from '@/lib/b2Types'

const BASE = '/api/v1'

function cleanBody(body: Row): Row {
  const out: Row = {}
  for (const [k, v] of Object.entries(body)) {
    if (v !== undefined) out[k] = v
  }
  return out
}

/** 通用记录列表：服务端已做逐对象鉴权与字段掩码裁剪；不支持业务 query 过滤（见 B2-FE-G12）。 */
export async function listRecords(resource: string, limit?: number): Promise<Row[]> {
  const res = await apiRequest<{ items?: unknown[] }>('GET', `${BASE}/staff/records/${encodeURIComponent(resource)}`, {
    query: limit ? { limit } : undefined,
  })
  return asRows(res.data?.items)
}

export async function getRecord(resource: string, id: string): Promise<Row> {
  const res = await apiRequest<Row>('GET', `${BASE}/staff/records/${encodeURIComponent(resource)}/${encodeURIComponent(id)}`)
  return asRow(res.data)
}

/**
 * 后端 routes.rs 对 cms-domain/cms-directory/crm-contact/{id} 仅绑定了 PATCH（静态路由优先于 {resource} 通用 GET），
 * 直接 GET 单条会返回 405；这三类对象回读统一走逐对象鉴权的列表接口后按 id 匹配。
 */
const LIST_ONLY_SINGLE_RESOURCES = new Set(['cms-domain', 'cms-directory', 'crm-contact'])

export async function getRecordOrList(resource: string, id: string): Promise<Row> {
  if (LIST_ONLY_SINGLE_RESOURCES.has(resource)) {
    const items = await listRecords(resource)
    return items.find((r) => str(r, 'id') === id) || {}
  }
  return getRecord(resource, id)
}

export async function patchRecord(resource: string, id: string, body: Row, version: number, scope?: string): Promise<Row> {
  const res = await apiRequest<Row>('PATCH', `${BASE}/staff/records/${encodeURIComponent(resource)}/${encodeURIComponent(id)}`, {
    body: cleanBody(body),
    version,
    idempotencyScope: scope,
  })
  return asRow(res.data)
}

async function postJson(path: string, body: Row, version = 1, scope?: string): Promise<Row> {
  const res = await apiRequest<Row>('POST', path, {
    body: cleanBody(body),
    version,
    idempotencyScope: scope || `POST:${path}`,
  })
  return asRow(res.data)
}

// ---------------- 模块 01：站点、域名、页面、装修、内容、表单、发布 ----------------

export const cmsB2Api = {
  createSite: (body: Row) => postJson(`${BASE}/staff/sites`, body, 1, 'cms.site.create'),
  updateSite: (id: string, body: Row, version: number) =>
    patchRecord('cms-site', id, body, version, `cms.site.update:${id}`),
  siteBranding: async (id: string, body: Row, version: number): Promise<Row> => {
    const r = await apiRequest<Row>('PATCH', `${BASE}/staff/sites/${id}/branding`, {
      body: cleanBody(body),
      version,
      idempotencyScope: `cms.site.branding:${id}`,
    })
    return asRow(r.data)
  },
  copySite: (id: string, code: string, name: string) =>
    postJson(`${BASE}/staff/sites/${id}/copies`, { code, name }, 1, `cms.site.copy:${id}:${code}`),
  transitionSite: (id: string, act: string, reason: string, version: number) =>
    postJson(`${BASE}/staff/actions/cms-site/${id}/${act}`, { reason }, version, `cms.site.trans:${id}:${act}`),

  createDomain: (siteId: string, host: string, primaryFlag: boolean) =>
    postJson(`${BASE}/staff/sites/${siteId}/domains`, { host, primary_flag: primaryFlag }, 1, `cms.domain.create:${siteId}:${host}`),

  createPage: (body: { site_id: string; title: string; kind: string; path: string; group_name?: string }) =>
    postJson(`${BASE}/staff/definitions/cms-page`, body, 1, `cms.page.create:${body.site_id}:${body.path}`),
  updatePage: (id: string, body: { title?: string; path?: string; group_name?: string }, version: number) =>
    patchRecord('cms-page', id, body as Row, version, `cms.page.update:${id}`),

  savePageVersion: (
    siteId: string,
    body: { page_id?: string; title: string; path: string; kind: string; layout: unknown; seo: Row },
    siteVersion: number,
  ) => postJson(`${BASE}/staff/sites/${siteId}/page-versions`, body as unknown as Row, siteVersion, `cms.pv.save:${siteId}`),

  createContentVersion: (body: { content_id?: string; kind: string; title: string; body: Row; media_ids?: string[] }) =>
    postJson(`${BASE}/staff/content-versions`, body as Row, 1, `cms.cv.create:${body.content_id || 'new'}:${body.title}`),

  createForm: (
    siteId: string,
    body: { code: string; title: string; kind: string; fields: unknown; guard: Row; success_action: Row },
    siteVersion: number,
  ) => postJson(`${BASE}/staff/sites/${siteId}/forms`, body as unknown as Row, siteVersion, `cms.form.create:${siteId}:${body.code}`),

  cmsAction: (resourceSlug: string, id: string, act: string, body: Row, version: number) =>
    postJson(`${BASE}/staff/actions/${resourceSlug}/${id}/${act}`, body, version, `cms.action:${resourceSlug}:${id}:${act}`),

  createRelease: (siteId: string, versions: string[], contentIds: string[], siteVersion: number) =>
    postJson(`${BASE}/staff/sites/${siteId}/releases`, { versions, content_ids: contentIds }, siteVersion, `cms.release.create:${siteId}`),

  restoreRelease: (releaseId: string, reason: string, version: number) =>
    postJson(`${BASE}/staff/releases/${releaseId}/restore`, { reason }, version, `cms.release.restore:${releaseId}`),

  renderPublic: async (host: string, path: string, terminal: 'pc' | 'h5'): Promise<Row> => {
    const res = await apiRequest<Row>('GET', `${BASE}/internal/site/render`, { query: { host, path, terminal } })
    return asRow(res.data)
  },

  publicForm: async (id: string, publicHost?: string): Promise<Row> => {
    const h = publicHost?.trim()
    const res = await apiRequest<Row>('GET', `${BASE}/public/forms/${id}`, h ? { headers: { 'X-Public-Site-Host': h } } : {})
    return asRow(res.data)
  },

  publicSubmit: (
    formId: string,
    body: { revision: number; payload: Row; attribution?: Row; consent: boolean; challenge?: string },
    revision: number,
    scope: string,
    publicHost?: string,
  ) =>
    apiRequest<Row>('POST', `${BASE}/public/forms/${formId}/submissions`, {
      body: cleanBody(body as unknown as Row),
      version: revision,
      idempotencyScope: scope,
      ...(publicHost?.trim() ? { headers: { 'X-Public-Site-Host': publicHost.trim() } } : {}),
    }).then((r) => asRow(r.data)),

  // ---- P2 放开：域名、栏目、页面主档、素材登记、活动/费用、SEO 规则与扫描、坐席台（TECH §14.3） ----
  patchDomain: (id: string, body: { primary_flag?: boolean; redirect_main?: boolean; certificate_ref?: string }, version: number) =>
    patchRecord('cms-domain', id, body as Row, version, `cms.domain.update:${id}`),
  domainAction: (id: string, act: string, reason: string, version: number) =>
    postJson(`${BASE}/staff/actions/cms-domain/${id}/${act}`, { reason }, version, `cms.domain.act:${id}:${act}`),

  createDirectory: (
    siteId: string,
    body: { title: string; parent_id?: string; position: number; terminal: string; page_id?: string },
  ) => postJson(`${BASE}/staff/sites/${siteId}/directories`, body as unknown as Row, 1, `cms.directory.create:${siteId}:${body.title}`),
  patchDirectory: (
    id: string,
    body: { title?: string; parent_id?: string; position?: number; terminal?: string; page_id?: string },
    version: number,
  ) => patchRecord('cms-directory', id, body as Row, version, `cms.directory.update:${id}`),
  directoryAction: (id: string, act: string, reason: string, version: number) =>
    postJson(`${BASE}/staff/actions/cms-directory/${id}/${act}`, { reason }, version, `cms.directory.act:${id}:${act}`),
  pageAction: (id: string, act: string, reason: string, version: number) =>
    postJson(`${BASE}/staff/actions/cms-page/${id}/${act}`, { reason }, version, `cms.page.act:${id}:${act}`),

  createMedia: (body: { file_id: string; folder: string; name: string; alt_text?: string }) =>
    postJson(`${BASE}/staff/media`, body as unknown as Row, 1, `cms.media.create:${body.file_id}`),

  createCampaign: (
    siteId: string,
    body: { channel: string; plan: string; page_id: string; starts_at: string; ends_at?: string },
  ) => postJson(`${BASE}/staff/sites/${siteId}/campaigns`, body as unknown as Row, 1, `cms.campaign.create:${siteId}:${body.channel}:${body.starts_at}`),
  createCampaignCost: (campaignId: string, body: { cost_no: string; start_on: string; end_on: string; amount: string }) =>
    postJson(`${BASE}/staff/campaigns/${campaignId}/costs`, body as unknown as Row, 1, `cms.cost.create:${body.cost_no}`),

  createSeoRule: (body: { site_id: string; kind: string; rule_key: string; target?: string; http_code?: number; settings?: Row }) =>
    postJson(`${BASE}/staff/definitions/cms-seo-rule`, body as unknown as Row, 1, `cms.seoRule.create:${body.site_id}:${body.kind}:${body.rule_key}`),
  seoRuleAction: (id: string, act: string, reason: string, version: number) =>
    postJson(`${BASE}/staff/actions/cms-seo-rule/${id}/${act}`, { reason }, version, `cms.seoRule.act:${id}:${act}`),
  seoIssueAction: (id: string, act: string, reason: string, version: number) =>
    postJson(`${BASE}/staff/actions/cms-seo-issue/${id}/${act}`, { reason }, version, `cms.seoIssue.act:${id}:${act}`),
  promptAction: (id: string, act: string, reason: string, version: number) =>
    postJson(`${BASE}/staff/actions/cms-prompt/${id}/${act}`, { reason }, version, `cms.prompt.act:${id}:${act}`),

  createSeoScan: (siteId: string, paths: string[]) =>
    postJson(`${BASE}/staff/sites/${siteId}/seo-scans`, { paths }, 1, `cms.seoScan:${siteId}:${paths.join(',')}`),
  jobProgress: async (jobId: string): Promise<Row> => {
    const r = await apiRequest<Row>('GET', `${BASE}/staff/jobs/${encodeURIComponent(jobId)}/progress`)
    return asRow(r.data)
  },

  chatAction: (id: string, act: string, body: { reason: string; receiver_id?: string }, version: number) =>
    postJson(`${BASE}/staff/actions/cms-chat/${id}/${act}`, body as unknown as Row, version, `cms.chat.act:${id}:${act}`),
  chatReply: (chatId: string, body: { body: string; file_id?: string }, version: number) =>
    postJson(`${BASE}/staff/chats/${chatId}/replies`, body as unknown as Row, version, `cms.chat.reply:${chatId}:${body.body.slice(0, 24)}`),
  chatTranscript: async (chatId: string, pageLimit = 100, maxPages = 10): Promise<{ items: Row[]; truncated: boolean }> => {
    const items: Row[] = []
    let cursor: string | undefined
    for (let p = 0; p < maxPages; p += 1) {
      const r = await apiRequest<{ items?: unknown[] }>('GET', `${BASE}/staff/chats/${encodeURIComponent(chatId)}/transcript`, {
        query: { limit: pageLimit, cursor },
      })
      items.push(...asRows(r.data?.items))
      if (!r.page?.has_more || !r.page.next_cursor) return { items, truncated: false }
      cursor = r.page.next_cursor
    }
    return { items, truncated: true }
  },
}

// ---------------- 文件与导出（P0-3 A） ----------------

export async function sha256HexOfBuffer(buf: ArrayBuffer): Promise<string> {
  const digest = await crypto.subtle.digest('SHA-256', buf)
  return Array.from(new Uint8Array(digest))
    .map((b) => b.toString(16).padStart(2, '0'))
    .join('')
}

export function bufferToBase64(buf: ArrayBuffer): string {
  const bytes = new Uint8Array(buf)
  let binary = ''
  const chunk = 0x8000
  for (let i = 0; i < bytes.length; i += chunk) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunk))
  }
  return btoa(binary)
}

export async function uploadControlledFile(
  file: { name: string; type: string; size: number; arrayBuffer: () => Promise<ArrayBuffer> },
  purpose = 'cms_media',
): Promise<{ fileId: string; uploadId: string }> {
  const mime = file.type || 'application/octet-stream'
  const init = await postJson(
    `${BASE}/staff/uploads`,
    { name: file.name, size: file.size, mime, purpose },
    1,
    `upload.init:${file.name}:${file.size}`,
  )
  const uploadId = String(init.id || init.upload_id || '')
  if (!uploadId) throw new ApiClientError(200, 'UPLOAD_INIT_INVALID', '上传会话响应缺少 id')
  const buf = await file.arrayBuffer()
  const digest = await sha256HexOfBuffer(buf)
  const content_base64 = bufferToBase64(buf)
  const done = await postJson(`${BASE}/staff/uploads/${uploadId}/complete`, { digest, content_base64 }, 1, `upload.complete:${uploadId}`)
  return { fileId: String(done.file_id || ''), uploadId }
}

/** 受控下载返回文件流而非 JSON envelope，必须用带 Cookie 的原生 fetch 并按响应解析错误。 */
export async function fetchControlledFile(fileId: string): Promise<{ blob: Blob; filename: string }> {
  const res = await fetch(`${BASE}/staff/files/${encodeURIComponent(fileId)}/content`, {
    method: 'GET',
    credentials: 'same-origin',
    cache: 'no-store',
    headers: { Accept: '*/*' },
  })
  if (!res.ok) {
    let code = `HTTP_${res.status}`
    let message = `下载失败（HTTP ${res.status}）`
    try {
      const j = (await res.json()) as Row
      if (typeof j.code === 'string') code = j.code
      if (typeof j.message === 'string') message = j.message
    } catch {
      // 非 JSON 错误体
    }
    throw new ApiClientError(res.status, code, message)
  }
  const cd = res.headers.get('content-disposition') || ''
  const m = /filename="?([^";]+)"?/i.exec(cd)
  const filename = m ? m[1] : `${fileId}`
  return { blob: await res.blob(), filename }
}

export async function requestExportCsv(objectType: string, fields: string[]): Promise<Row> {
  const r = await apiRequest<Row>('POST', `${BASE}/staff/exports`, {
    body: { object_type: objectType, fields, filters: {} },
    version: 1,
    idempotencyScope: `export:${objectType}:${fields.join(',')}`,
  })
  return asRow(r.data)
}

// ---------------- 模块 02 CRM ----------------

export const crmB2Api = {
  createLead: (body: Row) => postJson(`${BASE}/staff/leads`, body, 1, 'crm.lead.create'),
  patchLead: (id: string, body: Row, version: number) => patchRecord('crm-lead', id, body, version, `crm.lead.update:${id}`),
  batchAssign: (items: Row[], reason: string, scope: string) =>
    postJson(`${BASE}/staff/leads/assignments`, { items, reason }, 1, scope || 'crm.lead.assign'),
  convertLead: (id: string, body: Row, version: number, scope: string) =>
    postJson(`${BASE}/staff/leads/${id}/conversion`, body, version, scope || `crm.lead.convert:${id}`),
  leadAction: (id: string, act: string, body: { reason: string; pool_id?: string }, version: number) =>
    postJson(`${BASE}/staff/actions/crm-lead/${id}/${act}`, body, version, `crm.lead.act:${id}:${act}`),
  mergeLead: (sourceId: string, targetLeadId: string, reason: string, version: number) =>
    postJson(`${BASE}/staff/leads/${sourceId}/merge`, { target_lead_id: targetLeadId, reason }, version, `crm.lead.merge:${sourceId}:${targetLeadId}`),

  createCustomer: (body: Row) => postJson(`${BASE}/staff/customers`, body, 1, 'crm.customer.create'),
  patchCustomer: (id: string, body: Row, version: number) =>
    patchRecord('crm-customer', id, body, version, `crm.customer.update:${id}`),
  customerOverview: async (id: string): Promise<Row> => {
    const r = await apiRequest<Row>('GET', `${BASE}/staff/customers/${id}/overview`)
    return asRow(r.data)
  },
  addContact: (customerId: string, body: Row, version = 1) =>
    postJson(`${BASE}/staff/customers/${customerId}/contacts`, body, version, `crm.contact.add:${customerId}`),
  createProtection: (customerId: string, body: Row, version = 1) =>
    postJson(`${BASE}/staff/customers/${customerId}/protections`, body, version, `crm.protection.create:${customerId}`),
  createCollaborator: (customerId: string, body: Row, version = 1) =>
    postJson(`${BASE}/staff/customers/${customerId}/collaborators`, body, version, `crm.collab.grant:${customerId}`),
  transferCustomer: (customerId: string, body: Row, version: number) =>
    postJson(`${BASE}/staff/customers/${customerId}/transfer`, body, version, `crm.customer.transfer:${customerId}`),
  collaborationRequest: (body: Row) => postJson(`${BASE}/staff/collaboration-requests`, body, 1, `crm.review.collab:${body.customer_id}:${body.proposed_employee_id}`),
  ownershipAppeal: (body: Row) => postJson(`${BASE}/staff/ownership-appeals`, body, 1, `crm.review.appeal:${body.customer_id}:${body.proposed_employee_id}`),
  customerDeleteRequest: (customerId: string, reason: string) =>
    postJson(`${BASE}/staff/customers/${customerId}/delete-requests`, { reason }, 1, `crm.delete.req:${customerId}`),
  reviewAction: (id: string, act: string, reason: string, version: number) =>
    postJson(`${BASE}/staff/actions/crm-review/${id}/${act}`, { reason }, version, `crm.review.act:${id}:${act}`),
  inquiryAction: (id: string, act: string, body: { reason: string; lead_id?: string; customer_id?: string }, version: number) =>
    postJson(`${BASE}/staff/actions/crm-inquiry/${id}/${act}`, body, version, `crm.inquiry.act:${id}:${act}`),

  createFollow: (body: Row) => postJson(`${BASE}/staff/follows`, body, 1, 'crm.follow.create'),
  reviseFollow: (followId: string, body: Row, version: number) =>
    postJson(`${BASE}/staff/follows/${followId}/revisions`, body, version, `crm.follow.revise:${followId}`),
  createFollowPlan: (body: Row) => postJson(`${BASE}/staff/follow-plans`, body, 1, 'crm.plan.create'),
  planAction: (id: string, act: string, body: { reason?: string; follow_id?: string }, version: number) =>
    postJson(`${BASE}/staff/actions/crm-follow-plan/${id}/${act}`, body, version, `crm.plan.act:${id}:${act}`),

  createOpportunity: (body: Row) => postJson(`${BASE}/staff/opportunities`, body, 1, 'crm.opp.create'),
  patchOpportunity: (id: string, body: { name: string }, version: number) =>
    patchRecord('crm-opportunity', id, body as unknown as Row, version, `crm.opp.update:${id}`),
  advanceStage: (id: string, body: { stage_id: string; evidence_ids: string[]; reason?: string }, version: number) =>
    postJson(`${BASE}/staff/opportunities/${id}/stage`, body as unknown as Row, version, `crm.opp.stage:${id}:${body.stage_id}`),
  oppAction: (id: string, act: string, reason: string, version: number) =>
    postJson(`${BASE}/staff/actions/crm-opportunity/${id}/${act}`, { reason }, version, `crm.opp.act:${id}:${act}`),

  createQuote: (opportunityId: string, body: Row, oppVersion: number, scope: string) =>
    postJson(`${BASE}/staff/opportunities/${opportunityId}/quotes`, body, oppVersion, scope || `crm.quote.create:${opportunityId}`),
  quoteAction: (id: string, act: string, reason: string, version: number) =>
    postJson(`${BASE}/staff/actions/crm-quote/${id}/${act}`, { reason }, version, `crm.quote.act:${id}:${act}`),
  sendDelivery: (quoteId: string, body: { contact_id: string; channel: string; expire_at?: string }, version: number) =>
    postJson(`${BASE}/staff/quotes/${quoteId}/deliveries`, body as unknown as Row, version, `crm.quote.deliver:${quoteId}`),

  portalQuoteView: async (quoteId: string): Promise<Row> => {
    const r = await apiRequest<Row>('GET', `${BASE}/portal/quotes/${encodeURIComponent(quoteId)}`)
    return asRow(r.data)
  },

  createPool: (body: Row) => postJson(`${BASE}/staff/definitions/crm-pool`, body, 1, `crm.pool.create:${body.code}`),
  claimPool: (poolId: string, body: { kind: string; object_id: string; object_version: number }, version: number) =>
    postJson(`${BASE}/staff/pools/${poolId}/claims`, body, version, `crm.pool.claim:${poolId}:${body.object_id}`),
  poolAction: (id: string, act: string, reason: string, version: number) =>
    postJson(`${BASE}/staff/actions/crm-pool/${id}/${act}`, { reason }, version, `crm.pool.act:${id}:${act}`),

  listTodos: async (status?: string, limit = 100): Promise<Row[]> => {
    const r = await apiRequest<{ items?: unknown[] }>('GET', `${BASE}/staff/desk/todos`, { query: { status, limit } })
    return asRows(r.data?.items)
  },
  todoTarget: async (id: string): Promise<Row> => {
    const r = await apiRequest<Row>('GET', `${BASE}/staff/desk/todos/${encodeURIComponent(id)}/target`)
    return asRow(r.data)
  },

  // ---- P2 放开：客户五维流转/合并申请/联系人与协作/分配规则与流程配置/产品演示/门户成员（TECH §14.3） ----
  customerAction: (id: string, act: string, body: { reason: string; evidence_ids?: string[]; receiver_id?: string; until?: string }, version: number) =>
    postJson(`${BASE}/staff/actions/crm-customer/${id}/${act}`, body as unknown as Row, version, `crm.customer.act:${id}:${act}`),
  customerMergeRequest: (masterId: string, body: { duplicate_id: string; field_choices: Row; evidence_ids?: string[] }) =>
    postJson(`${BASE}/staff/customers/${masterId}/merge-requests`, body as unknown as Row, 1, `crm.merge.req:${masterId}:${body.duplicate_id}`),
  patchContact: (
    id: string,
    body: { name?: string; preferred?: string; methods?: Array<{ kind: string; value: string }> },
    version: number,
  ) => patchRecord('crm-contact', id, body as unknown as Row, version, `crm.contact.update:${id}`),
  contactEmploymentAction: (id: string, act: string, body: { reason: string; left_on?: string }, version: number) =>
    postJson(`${BASE}/staff/actions/crm-customer-contact/${id}/${act}`, body as unknown as Row, version, `crm.contact.emp:${id}:${act}`),
  collaboratorAction: (id: string, act: string, reason: string, version: number) =>
    postJson(`${BASE}/staff/actions/crm-collaborator/${id}/${act}`, { reason }, version, `crm.collab.revoke:${id}`),

  createRoutingRule: (body: { code: string; priority: number; method: string; criteria: Row; members: Array<{ employee_id: string; weight?: number }> }) =>
    postJson(`${BASE}/staff/routing-rules`, body as unknown as Row, 1, `crm.routeRule.create:${body.code}:${body.priority}`),
  createRouteMember: (body: { rule_id: string; employee_id: string; weight?: number; daily_cap?: number; holding_cap?: number }) =>
    postJson(`${BASE}/staff/definitions/crm-route-member`, body as unknown as Row, 1, `crm.routeMember.create:${body.rule_id}:${body.employee_id}`),
  createPipeline: (body: { code: string; name: string; criteria: Row }) =>
    postJson(`${BASE}/staff/definitions/crm-pipeline`, body as unknown as Row, 1, `crm.pipeline.create:${body.code}`),
  createStage: (body: { pipeline_id: string; name: string; sort: number; probability: string; required_data: Row; skip_allowed?: boolean; outcome?: string }) =>
    postJson(`${BASE}/staff/definitions/crm-stage`, body as unknown as Row, 1, `crm.stage.create:${body.pipeline_id}:${body.sort}:${body.name}`),
  routeRuleAction: (id: string, act: string, reason: string, version: number) =>
    postJson(`${BASE}/staff/actions/crm-route-rule/${id}/${act}`, { reason }, version, `crm.routeRule.act:${id}:${act}`),
  routeMemberAction: (id: string, act: string, reason: string, version: number) =>
    postJson(`${BASE}/staff/actions/crm-route-member/${id}/${act}`, { reason }, version, `crm.routeMember.act:${id}:${act}`),
  pipelineAction: (id: string, act: string, reason: string, version: number) =>
    postJson(`${BASE}/staff/actions/crm-pipeline/${id}/${act}`, { reason }, version, `crm.pipeline.act:${id}:${act}`),

  createDemo: (body: { opportunity_id: string; product_id: string; presenter_id: string; begin_at: string; end_at: string; attendees: string[] }) =>
    postJson(`${BASE}/staff/demos`, body as unknown as Row, 1, `crm.demo.create:${body.opportunity_id}:${body.begin_at}`),
  rescheduleDemo: (id: string, body: { begins_at: string; ends_at: string; reason: string }, version: number) =>
    postJson(`${BASE}/staff/demos/${id}/reschedule`, body as unknown as Row, version, `crm.demo.reschedule:${id}:${body.begins_at}`),
  demoAction: (id: string, act: string, reason: string, version: number, conclusion?: string) =>
    postJson(`${BASE}/staff/actions/crm-demo/${id}/${act}`, conclusion ? { reason, conclusion } : { reason }, version, `crm.demo.act:${id}:${act}`),

  portalMembers: async (maxPages = 10): Promise<Row[]> => {
    const items: Row[] = []
    let cursor: string | undefined
    for (let p = 0; p < maxPages; p += 1) {
      const r = await apiRequest<{ items?: unknown[] }>('GET', `${BASE}/portal/members`, { query: { limit: 100, cursor } })
      items.push(...asRows(r.data?.items))
      if (!r.page?.has_more || !r.page.next_cursor) break
      cursor = r.page.next_cursor
    }
    return items
  },
  patchPortalMember: (id: string, body: { department?: string; job_title?: string }, version: number) =>
    apiRequest<Row>('PATCH', `${BASE}/portal/members/${encodeURIComponent(id)}`, {
      body: cleanBody(body as Row),
      version,
      idempotencyScope: `portal.member.update:${id}`,
    }).then((r) => asRow(r.data)),
  disablePortalMember: (id: string, reason: string, version: number) =>
    postJson(`${BASE}/portal/members/${id}/disable`, { reason }, version, `portal.member.disable:${id}`),
}
