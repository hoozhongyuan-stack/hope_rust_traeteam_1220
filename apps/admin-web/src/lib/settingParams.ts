import type { ValidationResult } from './validators'
import { validateRatioValue } from './validators'

export interface ParamDescriptor {
  key: string
  label: string
  valueField: string
  valueType: 'int' | 'decimal' | 'ref' | 'methods' | 'boolean' | 'scope'
  min?: number
  max?: number
  sensitive: boolean
  approvalRequired: boolean
  unit?: string
  help: string
  options?: Array<{ label: string; value: string }>
}

/** 与 crates/settings/src/service.rs 的 PARAMS 常量表一致（共 8 个已登记参数键）。 */
export const PARAM_DESCRIPTORS: ParamDescriptor[] = [
  {
    key: 'approval.node_days',
    label: '审批节点时限（天）',
    valueField: 'days',
    valueType: 'int',
    min: 1,
    max: 30,
    sensitive: false,
    approvalRequired: false,
    unit: '天',
    help: '整数 1~30 天，仅影响新业务时限，不回写历史审批。',
  },
  {
    key: 'approval.remind_ratio',
    label: '审批临期提醒比例',
    valueField: 'ratio',
    valueType: 'decimal',
    sensitive: false,
    approvalRequired: false,
    help: '0 到 1 的十进制字符串（如 0.8 表示 80%），按原十进制文本提交，不做浮点换算。',
  },
  {
    key: 'approval.escalate_hours',
    label: '审批升级时限（小时）',
    valueField: 'hours',
    valueType: 'int',
    min: 1,
    max: 168,
    sensitive: false,
    approvalRequired: false,
    unit: '小时',
    help: '整数 1~168 小时。',
  },
  {
    key: 'finance.bank_account',
    label: '收款账户凭据引用',
    valueField: 'credential_ref',
    valueType: 'ref',
    sensitive: true,
    approvalRequired: true,
    help: '敏感参数：仅允许填写凭据引用编号（不可填写银行卡号明文），预览与列表仅显示掩码，且须独立复核。',
  },
  {
    key: 'security.login_methods',
    label: '允许的登录方式',
    valueField: 'methods',
    valueType: 'methods',
    sensitive: false,
    approvalRequired: true,
    help: '至少选择一种登录方式；重大安全变更需另一名有权人员复核。',
    options: [
      { label: '口令登录（password）', value: 'password' },
      { label: '多因素验证（mfa）', value: 'mfa' },
      { label: '单点登录（sso）', value: 'sso' },
      { label: 'OIDC（oidc，后端外部通道后续批次）', value: 'oidc' },
    ],
  },
  {
    key: 'security.mfa_required',
    label: '强制多因素验证',
    valueField: 'enabled',
    valueType: 'boolean',
    sensitive: false,
    approvalRequired: true,
    help: '布尔开关。开启/关闭均属于登录安全重大变更，须独立复核。',
  },
  {
    key: 'data.export_scope',
    label: '数据导出范围上限',
    valueField: 'scope',
    valueType: 'scope',
    sensitive: false,
    approvalRequired: true,
    help: '仅允许 self / dept / all，涉及对外数据范围，须独立复核。',
    options: [
      { label: '仅本人（self）', value: 'self' },
      { label: '本部门（dept）', value: 'dept' },
      { label: '全部（all）', value: 'all' },
    ],
  },
  {
    key: 'restore.source',
    label: '恢复源凭据引用',
    valueField: 'credential_ref',
    valueType: 'ref',
    sensitive: true,
    approvalRequired: true,
    help: '敏感参数：仅允许填写凭据引用编号，界面与预览只展示掩码，须独立复核。',
  },
]

export function findParamDescriptor(key: string): ParamDescriptor | undefined {
  return PARAM_DESCRIPTORS.find((p) => p.key === key)
}

export function defaultParamDraft(desc: ParamDescriptor): unknown {
  switch (desc.valueType) {
    case 'int':
      return desc.min ?? 1
    case 'decimal':
      return '0.80'
    case 'ref':
      return ''
    case 'methods':
      return ['password']
    case 'boolean':
      return true
    case 'scope':
      return 'dept'
  }
}

export function buildSettingValue(paramKey: string, draft: unknown): Record<string, unknown> {
  const desc = findParamDescriptor(paramKey)
  if (!desc) return {}
  if (desc.valueType === 'decimal') return { [desc.valueField]: String(draft ?? '').trim() }
  if (desc.valueType === 'int') return { [desc.valueField]: Number(draft) }
  if (desc.valueType === 'ref') return { [desc.valueField]: String(draft ?? '').trim() }
  if (desc.valueType === 'methods') return { [desc.valueField]: Array.isArray(draft) ? draft : [] }
  if (desc.valueType === 'boolean') return { [desc.valueField]: Boolean(draft) }
  return { [desc.valueField]: String(draft ?? '') }
}

export function validateParamDraft(paramKey: string, draft: unknown): ValidationResult {
  const desc = findParamDescriptor(paramKey)
  if (!desc) return { ok: false, field: 'param_key', message: '未登记的参数键' }
  switch (desc.valueType) {
    case 'int': {
      const n = Number(draft)
      if (!Number.isInteger(n) || n < (desc.min ?? 1) || n > (desc.max ?? 100)) {
        return { ok: false, field: desc.valueField, message: `须为 ${desc.min}~${desc.max} 的整数` }
      }
      return { ok: true }
    }
    case 'decimal':
      return validateRatioValue(String(draft ?? ''))
    case 'ref': {
      const s = String(draft ?? '').trim()
      if (!s || Array.from(s).length > 200) {
        return { ok: false, field: desc.valueField, message: '凭据引用必填且不超过 200 字符（禁止填写密钥或账号明文）' }
      }
      return { ok: true }
    }
    case 'methods': {
      if (!Array.isArray(draft) || draft.length === 0) {
        return { ok: false, field: desc.valueField, message: '至少选择一种登录方式' }
      }
      const allowed = new Set(['password', 'mfa', 'sso', 'oidc'])
      if (!draft.every((v) => typeof v === 'string' && allowed.has(v))) {
        return { ok: false, field: desc.valueField, message: '包含未知登录方式' }
      }
      return { ok: true }
    }
    case 'boolean':
      return typeof draft === 'boolean'
        ? { ok: true }
        : { ok: false, field: desc.valueField, message: '必须为布尔值' }
    case 'scope':
      return draft === 'self' || draft === 'dept' || draft === 'all'
        ? { ok: true }
        : { ok: false, field: desc.valueField, message: '仅允许 self / dept / all' }
  }
}
