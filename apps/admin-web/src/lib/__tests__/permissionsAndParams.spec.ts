import { describe, expect, it } from 'vitest'
import type { MeInfo } from '@/types/api'
import { PERMISSION_CATALOG, hasPermission, hasResourceAction, permissionLabel } from '../permissions'
import { PARAM_DESCRIPTORS, buildSettingValue, defaultParamDraft, findParamDescriptor, validateParamDraft } from '../settingParams'
import { SENSITIVE_PARAM_KEYS } from '../mask'

const baseMe: MeInfo = {
  account_id: '01900000-0000-7000-8000-0000000000a1',
  realm: 'staff',
  display_name: '测试员',
  employee_id: null,
  customer_id: null,
  member_id: null,
  session_id: '01900000-0000-7000-8000-0000000000s1',
  site_id: null,
  primary_dept_id: null,
  permissions: [
    { api_id: 'API-09-055', code: 'api.09.055', resource: 'org_dept', action: 'list' },
  ],
}

describe('REQ-09.3/9.4 权限点目录与按钮可见性', () => {
  it('目录内权限按 me.permissions 精确判定（大小写与 code 兼容）', () => {
    expect(hasPermission(null, 'API-09-055')).toBe(false)
    expect(hasPermission(baseMe, 'API-09-055')).toBe(true)
    expect(hasPermission(baseMe, 'api-09-055'.toUpperCase())).toBe(true)
    expect(hasPermission(baseMe, 'api.09.055')).toBe(true)
    // 未授予的新建部门权限隐藏
    expect(hasPermission(baseMe, 'API-09-001')).toBe(false)
    expect(hasPermission({ ...baseMe, permissions: [] }, 'api.09.055')).toBe(false)
  })

  it('目录外权限 fail-closed：未在 me.permissions 显式出现一律拒绝', () => {
    expect(hasPermission(baseMe, 'API-99-999')).toBe(false)
    expect(hasPermission(baseMe, 'api.99.999')).toBe(false)
    expect(hasResourceAction(baseMe, 'org_handover', 'list')).toBe(false)
    expect(hasResourceAction(baseMe, 'org_dept', 'list')).toBe(true)
    expect(hasResourceAction(baseMe, 'org_dept', 'create')).toBe(false)
    expect(hasResourceAction(null, 'org_dept', 'list')).toBe(false)
    // 显式出现在 me.permissions 的目录外点位可按 resource/action 放行
    const extended: MeInfo = {
      ...baseMe,
      permissions: [
        ...baseMe.permissions,
        { api_id: 'API-02-002', code: 'api.02.002', resource: 'crm_lead', action: 'create' },
      ],
    }
    expect(hasPermission(extended, 'API-02-002')).toBe(true)
    expect(hasResourceAction(extended, 'crm_lead', 'create')).toBe(true)
    expect(hasResourceAction(extended, 'crm_lead', 'assign')).toBe(false)
    expect(permissionLabel('API-09-055')).toContain('org_dept')
    expect(permissionLabel('API-XX')).toBe('API-XX')
    expect(PERMISSION_CATALOG.size).toBeGreaterThanOrEqual(90)
  })
})

describe('API-15-003/004 参数键目录与值构建（与后端 PARAMS 一一对应）', () => {
  it('参数目录恰为后端登记的 8 个键，敏感参数与掩码集合一致', () => {
    const keys = PARAM_DESCRIPTORS.map((d) => d.key).sort()
    expect(keys).toEqual(
      [
        'approval.node_days',
        'approval.remind_ratio',
        'approval.escalate_hours',
        'finance.bank_account',
        'security.login_methods',
        'security.mfa_required',
        'data.export_scope',
        'restore.source',
      ].sort(),
    )
    for (const d of PARAM_DESCRIPTORS) {
      expect(findParamDescriptor(d.key)?.key).toBe(d.key)
      if (d.sensitive) expect(SENSITIVE_PARAM_KEYS.has(d.key)).toBe(true)
      const def = defaultParamDraft(d)
      const validSample = d.valueType === 'ref' ? 'REF-SAMPLE-01' : def
      if (d.valueType === 'ref') expect(def).toBe('')
      expect(validateParamDraft(d.key, validSample).ok).toBe(true)
      const built = buildSettingValue(d.key, validSample)
      expect(Object.keys(built)).toHaveLength(1)
      expect(built).toHaveProperty([d.valueField])
    }
    expect(findParamDescriptor('not.registered')).toBeUndefined()
    expect(buildSettingValue('not.registered', 1)).toEqual({})
  })

  it('参数值边界校验与类型构造：单键对象、十进制字符串、凭据引用、登录方式', () => {
    expect(buildSettingValue('approval.node_days', 7)).toEqual({ days: 7 })
    expect(buildSettingValue('approval.remind_ratio', ' 0.80 ')).toEqual({ ratio: '0.80' })
    expect(buildSettingValue('security.mfa_required', false)).toEqual({ enabled: false })
    expect(buildSettingValue('data.export_scope', 'self')).toEqual({ scope: 'self' })
    expect(buildSettingValue('finance.bank_account', ' REF-1 ')).toEqual({ credential_ref: 'REF-1' })
    expect(buildSettingValue('security.login_methods', ['password'])).toEqual({ methods: ['password'] })

    expect(validateParamDraft('approval.node_days', 0).ok).toBe(false)
    expect(validateParamDraft('approval.node_days', 31).ok).toBe(false)
    expect(validateParamDraft('approval.node_days', 1.5).ok).toBe(false)
    expect(validateParamDraft('approval.escalate_hours', 169).ok).toBe(false)
    expect(validateParamDraft('approval.remind_ratio', '1.2').ok).toBe(false)
    expect(validateParamDraft('finance.bank_account', '').ok).toBe(false)
    expect(validateParamDraft('finance.bank_account', 'x'.repeat(201)).ok).toBe(false)
    expect(validateParamDraft('security.login_methods', []).ok).toBe(false)
    expect(validateParamDraft('security.login_methods', ['magic']).ok).toBe(false)
    expect(validateParamDraft('security.mfa_required', 'true').ok).toBe(false)
    expect(validateParamDraft('data.export_scope', 'everyone').ok).toBe(false)
    expect(validateParamDraft('unknown.key', 1).ok).toBe(false)
  })
})
