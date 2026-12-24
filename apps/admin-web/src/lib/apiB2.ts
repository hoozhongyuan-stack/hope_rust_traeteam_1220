import { apiRequest, ApiClientError } from '@/lib/http'
import { asRow, asRows, type Row } from '@/lib/b2Types'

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

  publicForm: async (id: string): Promise<Row> => {
    const res = await apiRequest<Row>('GET', `${BASE}/public/forms/${id}`)
    return asRow(res.data)
  },

  publicSubmit: (formId: string, body: { revision: number; payload: Row; attribution?: Row; consent: boolean; challenge?: string }, revision: number, scope: string) =>
    postJson(`${BASE}/public/forms/${formId}/submissions`, body as unknown as Row, revision, scope),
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
}
