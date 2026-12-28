import { describe, expect, it } from 'vitest'
import {
  APPROVAL_RESOURCE_SPECS,
  CONDITION_OPERATORS,
  CRITICAL_SUPPLEMENT_FIELDS,
  MODULE10_PAGES,
  SM_CATALOG,
  WF_ACTION_LABELS,
  WF_DECISION_LABELS,
  WF_EXECUTION_STATE_META,
  WF_INSTANCE_STATE_META,
  WF_NODE_KINDS,
  WF_NODE_KIND_LABELS,
  WF_PAUSE_KIND_LABELS,
  WF_PERMISSIONS,
  WF_PERMISSION_CODE_SET,
  WF_ROUTE_MODE_LABELS,
  WF_TASK_KIND_LABELS,
  WF_TASK_STATE_META,
  WF_VERSION_STATE_META,
  WF_VOTE_MODES,
  WF_VOTE_MODE_LABELS,
  approvalSpecOf,
  findSmEdge,
  metaOf,
  wfApiId,
  wfPerm,
} from '../workflowCatalog'

describe('REQ-10 模块10 权限目录与页面绑定（api.10.*，不写死角色）', () => {
  it('登记 56 项权限点，编号与 API-10 三位编码一一对应', () => {
    expect(WF_PERMISSIONS).toHaveLength(56)
    expect(WF_PERMISSION_CODE_SET.size).toBe(56)
    WF_PERMISSIONS.forEach((p, i) => {
      expect(p.apiNo).toBe(i + 1)
      expect(p.code).toBe(`api.10.${String(i + 1).padStart(3, '0')}`)
      expect(p.apiId).toBe(`API-10-${String(i + 1).padStart(3, '0')}`)
      expect(p.label.length).toBeGreaterThan(0)
      expect(p.resource.length).toBeGreaterThan(0)
      expect(p.action.length).toBeGreaterThan(0)
    })
    expect(wfPerm(1)).toBe('api.10.001')
    expect(wfPerm(53)).toBe('api.10.053')
    expect(wfApiId(56)).toBe('API-10-056')
  })

  it('UI-10-01～UI-10-08 八页编号、路径唯一，正式 52 项 + 4 项补口合计覆盖 56 项', () => {
    expect(MODULE10_PAGES.map((p) => p.uiCode)).toEqual([
      'UI-10-01', 'UI-10-02', 'UI-10-03', 'UI-10-04',
      'UI-10-05', 'UI-10-06', 'UI-10-07', 'UI-10-08',
    ])
    expect(new Set(MODULE10_PAGES.map((p) => p.path)).size).toBe(8)
    expect(new Set(MODULE10_PAGES.map((p) => p.routeName)).size).toBe(8)
    for (const p of MODULE10_PAGES) {
      expect(p.path.startsWith('/approval/')).toBe(true)
      expect(p.anyPermissions.length).toBeGreaterThan(0)
      expect(p.anyPermissions.every((c) => c.startsWith('api.10.'))).toBe(true)
      expect(p.permission).toBeUndefined()
    }
    const allBound = MODULE10_PAGES.flatMap((p) => [...p.boundApis, ...p.supplementaryApis])
    expect(new Set(allBound).size).toBe(56)
    for (let i = 1; i <= 52; i++) {
      expect(MODULE10_PAGES.some((p) => p.boundApis.includes(i))).toBe(true)
    }
    const supp = MODULE10_PAGES.flatMap((p) => p.supplementaryApis)
    expect([...supp].sort((a, b) => a - b)).toEqual([53, 54, 55, 56])
  })

  it('8 组状态机共 40 条边，动作码可大小写不敏感检索', () => {
    expect(SM_CATALOG).toHaveLength(8)
    const total = SM_CATALOG.reduce((acc, g) => acc + g.edges.length, 0)
    expect(total).toBe(40)
    expect(SM_CATALOG.map((g) => g.id)).toEqual([
      'SM1001-1', 'SM1002-1', 'SM1006-1', 'SM1007-1',
      'SM1008-1', 'SM1009-1', 'SM1012-1', 'SM1014-1',
    ])
    expect(findSmEdge('sm1006-1-a03')?.name).toBe('补交')
    expect(findSmEdge('SM1014-1-A04')?.apiNos).toEqual([12])
    expect(findSmEdge('SM9999-1-A01')).toBeUndefined()
    expect(findSmEdge('')).toBeUndefined()
    expect(findSmEdge(null)).toBeUndefined()
    expect(findSmEdge(undefined)).toBeUndefined()
  })

  it('枚举元数据与 26 类 ApprovalBindingSpec 白名单查询', () => {
    expect(metaOf(WF_INSTANCE_STATE_META, 'processing').label).toBe('审批中')
    expect(metaOf(WF_VERSION_STATE_META, 'draft').label).toBe('草稿')
    expect(metaOf(WF_INSTANCE_STATE_META, 'unknown_x')).toEqual({ label: 'unknown_x', type: 'info' })
    expect(metaOf(WF_INSTANCE_STATE_META, null)).toEqual({ label: '未知', type: 'info' })
    expect(metaOf(WF_INSTANCE_STATE_META, '')).toEqual({ label: '未知', type: 'info' })

    expect(APPROVAL_RESOURCE_SPECS).toHaveLength(26)
    const ct = approvalSpecOf('ct_version')
    expect(ct?.canonicalAction).toBe('sm0303-1-a03')
    expect(ct?.snapshotSupported).toBe(true)
    expect(ct?.hasVerifier).toBe(true)
    expect(ct?.snapshotFields).toContain('fixed_amount')
    expect(approvalSpecOf('crm_quote')?.snapshotFields).toEqual([])
    expect(approvalSpecOf('pm_project')?.snapshotSupported).toBe(false)
    expect(approvalSpecOf('not_exist')).toBeUndefined()
    expect(approvalSpecOf('')).toBeUndefined()
    expect(approvalSpecOf(null)).toBeUndefined()

    expect(WF_NODE_KINDS).toHaveLength(8)
    expect(WF_VOTE_MODES).toEqual(['sequential', 'all', 'any'])
    expect(Object.keys(WF_NODE_KIND_LABELS)).toHaveLength(8)
    expect(Object.keys(WF_VOTE_MODE_LABELS)).toHaveLength(3)
    expect(Object.keys(WF_TASK_STATE_META)).toHaveLength(4)
    expect(Object.keys(WF_EXECUTION_STATE_META)).toHaveLength(5)
    expect(CONDITION_OPERATORS.map((o) => o.value)).toEqual(['eq', 'ne', 'gt', 'gte', 'lt', 'lte'])
    expect(WF_DECISION_LABELS.return).toBe('退回补正')
    expect(WF_ROUTE_MODE_LABELS.add_sign).toBe('加签')
    expect(WF_TASK_KIND_LABELS.vote).toBe('审批表决')
    expect(WF_PAUSE_KIND_LABELS.no_approver).toBe('无人可审')
    expect(WF_ACTION_LABELS['sm1006-1-a08']).toBe('撤回申请')
    expect(CRITICAL_SUPPLEMENT_FIELDS).toContain('amount')
    expect(CRITICAL_SUPPLEMENT_FIELDS.length).toBeGreaterThan(10)
  })
})
