import { describe, expect, it } from 'vitest'
import {
  AI_ADMIN_PAGES,
  AI_RECORD_DEFS,
  AI_STATE_EDGES,
  CHANNEL_TYPES,
  EGRESS_DATA_CLASSES,
  EGRESS_PURPOSES,
  G14_RESOURCES,
  HARD_FORBIDDEN_SAMPLE_METHODS,
  HARD_FORBIDDEN_TOKENS,
  MODEL_CAPABILITIES,
  PREVIEW_TARGET_SPECS,
  QUOTA_SCOPE_HINTS,
  QUOTA_UNITS,
  REGISTERED_TOOL_METHODS,
  ROUTE_LABEL_MAPS,
  STATE_LABEL_MAPS,
  TOOL_MODES,
  TOOL_SPEC_FIELD_TYPES,
  aiApiId,
  aiPerm,
  stateLabel,
} from '../aiCatalog'
import { isHardForbiddenTool, isRegisteredSafeMethod } from '../aiRules'

describe('REQ-12 / UI-12-01～09 aiCatalog 目录与元数据', () => {
  it('UI-12-01～09 PC 后台目录仅含 7 个后台页面（05/06 在官网/客户中心），权限码与路由齐备', () => {
    expect(AI_ADMIN_PAGES.map((p) => p.uiCode)).toEqual([
      'UI-12-01', 'UI-12-02', 'UI-12-03', 'UI-12-04', 'UI-12-07', 'UI-12-08', 'UI-12-09',
    ])
    const paths = AI_ADMIN_PAGES.map((p) => p.path)
    expect(new Set(paths).size).toBe(7)
    expect(paths).not.toContain('/ai/public')
    for (const page of AI_ADMIN_PAGES) {
      expect(page.title.length).toBeGreaterThan(0)
      expect(page.shortTitle.length).toBeGreaterThan(0)
      expect(page.summary.length).toBeGreaterThan(0)
      expect(page.path.startsWith('/ai/')).toBe(true)
      expect(page.anyPermissions.length).toBeGreaterThan(0)
      for (const perm of page.anyPermissions) expect(perm).toMatch(/^api\.12\.\d{3}$/)
    }
  })

  it('API-12-050～085 18 组记录定义 resource/tableNo/权限与安全过滤白名单完整', () => {
    const keys = Object.keys(AI_RECORD_DEFS)
    expect(keys).toHaveLength(18)
    for (const [key, def] of Object.entries(AI_RECORD_DEFS)) {
      expect(def.resource).toBe(key)
      expect(def.tableNo).toMatch(/^12\.\d{2}$/)
      expect(def.listApi).toMatch(/^API-12-0[5-6]\d$/)
      expect(def.detailApi).toMatch(/^API-12-0[6-8]\d$/)
      expect(def.listPerm).toMatch(/^api\.12\.\d{3}$/)
      expect(def.detailPerm).toMatch(/^api\.12\.\d{3}$/)
      expect(Array.isArray(def.safeServerParams)).toBe(true)
      expect(def.label.length).toBeGreaterThan(0)
    }
    // CT-13 / API-12-061 引用记录白名单不含 title 等危险搜索参数
    expect(AI_RECORD_DEFS['ai-citation']?.safeServerParams).toEqual(['call_id', 'chunk_id', 'message_id'])
    expect(AI_RECORD_DEFS['ai-agent']?.safeServerParams).toEqual([])
  })

  it('API-12-033 工具模式、字段类型与 19 个注册安全方法 / 硬禁样本对齐 defs.rs', () => {
    expect(TOOL_MODES.map((m) => m.value)).toEqual(['query', 'draft', 'confirm', 'approve'])
    expect(TOOL_SPEC_FIELD_TYPES.map((t) => t.value)).toEqual(['string', 'integer', 'number', 'boolean', 'array', 'object'])
    expect(REGISTERED_TOOL_METHODS).toHaveLength(19)
    expect(new Set(REGISTERED_TOOL_METHODS).size).toBe(19)
    for (const m of REGISTERED_TOOL_METHODS) {
      expect(isRegisteredSafeMethod(m)).toBe(true)
      expect(isHardForbiddenTool({ method: m })).toBe(false)
    }
    expect(isRegisteredSafeMethod('crm.customer.delete')).toBe(false)

    for (const sample of HARD_FORBIDDEN_SAMPLE_METHODS) {
      expect(isHardForbiddenTool({ method: sample })).toBe(true)
    }
    expect(HARD_FORBIDDEN_TOKENS).toContain('refund')
    expect(HARD_FORBIDDEN_TOKENS).toContain('approve')
    expect(HARD_FORBIDDEN_TOKENS.length).toBeGreaterThanOrEqual(30)
  })

  it('REQ-12 模型能力、外传用途/数据类别、渠道、额度单位与 G14 受控上下文白名单常量结构', () => {
    expect(MODEL_CAPABILITIES.map((c) => c.value)).toEqual(['chat', 'embedding', 'rerank'])
    expect(EGRESS_PURPOSES.map((c) => c.value)).toEqual(['inference', 'embedding', 'parse'])
    expect(EGRESS_DATA_CLASSES.map((c) => c.value)).toEqual(['public', 'internal', 'customer_confidential'])
    expect(CHANNEL_TYPES.map((c) => c.value)).toEqual(['visitor', 'portal', 'staff'])
    expect(QUOTA_UNITS.map((c) => c.value)).toEqual(['count', 'token', 'currency'])
    expect(QUOTA_SCOPE_HINTS.map((s) => s.prefix)).toContain('global')
    expect(G14_RESOURCES.map((r) => r.value)).toEqual(['crm_customer', 'crm_opportunity', 'crm_lead', 'ct_contract', 'svc_ticket'])
    for (const r of G14_RESOURCES) {
      expect(r.fields.length).toBeGreaterThan(0)
      expect(r.fields.every((f) => f.key && f.label)).toBe(true)
    }
    expect(Object.keys(PREVIEW_TARGET_SPECS)).toEqual(['crm_opportunity', 'crm_contact', 'crm_intent'])
  })

  it('REQ-12 状态机边与状态文案映射覆盖各资源受控转换', () => {
    for (const [resource, edges] of Object.entries(AI_STATE_EDGES)) {
      expect(edges.length).toBeGreaterThan(0)
      for (const e of edges) {
        expect(e.perm).toMatch(/^api\.12\.\d{3}$/)
        expect(e.apiNo).toMatch(/^API-12-\d{3}$/)
        expect(['POST', 'PATCH']).toContain(e.method)
        expect(e.actionCode).toMatch(/^sm12\d{2}-1-a\d{2}$/)
        expect(resource.length).toBeGreaterThan(0)
      }
    }
    expect(STATE_LABEL_MAPS.version.draft).toBe('草稿')
    expect(ROUTE_LABEL_MAPS.local).toContain('本地模型')
    expect(ROUTE_LABEL_MAPS.external).toContain('外部模型桩')
    expect(ROUTE_LABEL_MAPS.degrade).toContain('降级')
  })

  it('UI-12-01 aiPerm / aiApiId 规范化 001～999 权限编号并处理非数字输入', () => {
    expect(aiPerm(1)).toBe('api.12.001')
    expect(aiPerm('7')).toBe('api.12.007')
    expect(aiPerm(' 23 ')).toBe('api.12.023')
    expect(aiPerm('api.12.5')).toBe('api.12.005')
    expect(aiPerm('API-12-15')).toBe('api.12.015')
    expect(aiPerm(999)).toBe('api.12.999')
    expect(aiPerm(0)).toBe('api.12.0')
    expect(aiPerm(-1)).toBe('api.12.-1')
    expect(aiPerm(1000)).toBe('api.12.1000')
    expect(aiPerm('1.5')).toBe('api.12.1.5')
    expect(aiPerm('abc')).toBe('api.12.abc')
    expect(aiPerm('')).toBe('api.12.')

    expect(aiApiId(1)).toBe('API-12-001')
    expect(aiApiId('api.12.61')).toBe('API-12-061')
    expect(aiApiId('abc')).toBe('API-12-ABC')
  })

  it('UI-12-01 stateLabel 空值占位、布尔/数字键转换与未知回退原值', () => {
    expect(stateLabel('booleanActive', true)).toBe('已启用')
    expect(stateLabel('booleanActive', false)).toBe('未启用')
    expect(stateLabel('booleanActive', 'true')).toBe('已启用')
    expect(stateLabel('version', 'draft')).toBe('草稿')
    expect(stateLabel('operation', 'partial')).toBe('部分成功')
    expect(stateLabel('feedbackRating', 5)).toBe('有帮助')
    expect(stateLabel('version', null)).toBe('—')
    expect(stateLabel('version', undefined)).toBe('—')
    expect(stateLabel('version', '')).toBe('—')
    expect(stateLabel('version', 'custom_state')).toBe('custom_state')
    expect(stateLabel('not_a_group', 'raw')).toBe('raw')
  })
})
