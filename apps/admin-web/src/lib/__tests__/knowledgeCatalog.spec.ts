import { describe, expect, it } from 'vitest'
import {
  KB_ACCESS_ACTIONS,
  KB_ACTIONS,
  KB_ENTRY_KINDS,
  KB_KINDS,
  KB_PERMISSIONS,
  KB_RECORD_DEFS,
  KB_SUBJECT_KINDS,
  MODULE11_PAGES,
  UI_11_09_HIDDEN_META,
  isKbVisibility,
  kbApiId,
  kbPerm,
  kbRecordDef,
  kbVisibilityOptions,
} from '../knowledgeCatalog'

describe('REQ-11 UI-11 knowledgeCatalog：权限点、页面清单与枚举闭集（不含 UI-11-09）', () => {
  it('UI-11 / CT-15 kbPerm 与 kbApiId 生成三位编号，73 个权限点齐全', () => {
    expect(kbPerm(1)).toBe('api.11.001')
    expect(kbPerm(73)).toBe('api.11.073')
    expect(kbApiId(11)).toBe('API-11-011')
    expect(KB_PERMISSIONS).toHaveLength(73)
    expect(new Set(KB_PERMISSIONS.map((p) => p.code)).size).toBe(73)
    expect(KB_PERMISSIONS.every((p) => p.code.startsWith('api.11.'))).toBe(true)
  })

  it('UI-11 常态开放后台页面恰好 6 个，绝无 UI-11-09 或语义索引入口', () => {
    expect(MODULE11_PAGES).toHaveLength(6)
    expect(MODULE11_PAGES.map((p) => p.uiCode)).toEqual([
      'UI-11-01',
      'UI-11-02',
      'UI-11-03',
      'UI-11-04',
      'UI-11-05',
      'UI-11-08',
    ])
    const serialized = JSON.stringify(MODULE11_PAGES)
    expect(serialized).not.toContain('UI-11-09')
    expect(serialized).not.toContain('embedding')
    expect(serialized).not.toContain('/knowledge/embedding')
    for (const p of MODULE11_PAGES) {
      expect(p.staffOnly).toBe(true)
      expect(p.anyPermissions.length).toBeGreaterThan(0)
      expect(p.anyPermissions.every((c) => c.startsWith('api.11.'))).toBe(true)
    }
    expect(UI_11_09_HIDDEN_META.uiCode).toBe('UI-11-09')
    expect(UI_11_09_HIDDEN_META.outOfScope).toBe(true)
  })

  it('TBD-101 空间 kind / visibility 组合与 defs::is_visibility 一致', () => {
    expect(KB_KINDS).toEqual(['internal', 'customer', 'public'])
    expect(kbVisibilityOptions('public')).toEqual(['public', 'scope', 'restricted'])
    expect(kbVisibilityOptions('customer')).toEqual(['restricted', 'scope', 'public'])
    expect(kbVisibilityOptions('internal')).toEqual(['private', 'internal', 'restricted', 'scope', 'creator'])
    expect(kbVisibilityOptions('unknown')).toEqual([])
    expect(isKbVisibility('internal', 'public')).toBe(false)
    expect(isKbVisibility('public', 'public')).toBe(true)
    expect(isKbVisibility('customer', 'scope')).toBe(true)
    expect(isKbVisibility('customer', 'internal')).toBe(false)
  })

  it('闭集：目录 7 个动作、5 类主体、3 类条目、记录筛选白名单精确', () => {
    expect(KB_ACCESS_ACTIONS).toEqual(['search', 'read', 'download', 'write', 'review', 'publish', 'admin'])
    expect(KB_SUBJECT_KINDS).toEqual(['department', 'account', 'role', 'customer', 'project'])
    expect(KB_ENTRY_KINDS).toEqual(['doc', 'faq', 'tutorial'])

    expect(Object.keys(KB_RECORD_DEFS)).toHaveLength(14)
    expect(kbRecordDef('kb-access').filters).toEqual(['space_id', 'folder_id'])
    expect(kbRecordDef('kb-access').filters).not.toContain('entry_id')
    expect(kbRecordDef('kb-link').filters).toEqual(['revision_id', 'target_id'])
    expect(kbRecordDef('kb-link').filters).not.toContain('entry_id')
    expect(kbRecordDef('kb-feedback').listApiNo).toBe(54)
    expect(kbRecordDef('kb-feedback').readApiNo).toBe(68)
    expect(() => kbRecordDef('kb-embedding')).toThrow()
  })

  it('统一动作目录：尾码、资源 kebab、权限编号与 conclusion 需求匹配契约', () => {
    expect(KB_ACTIONS['space.disable']).toMatchObject({ apiNo: 22, resource: 'kb-space', tail: 'sm1101-1-a01' })
    expect(KB_ACTIONS['space.enable'].tail).toBe('sm1101-1-a02')
    expect(KB_ACTIONS['entry.activate'].tail).toBe('sm1103-1-a01')
    expect(KB_ACTIONS['entry.archive'].tail).toBe('sm1103-1-a02')
    expect(KB_ACTIONS['entry.recycle'].tail).toBe('sm1103-1-a03')
    expect(KB_ACTIONS['entry.restore'].tail).toBe('sm1103-1-a06')
    expect(KB_ACTIONS['revision.return']).toMatchObject({ apiNo: 28, tail: 'sm1104-1-a03' })
    expect(KB_ACTIONS['revision.approve']).toMatchObject({ apiNo: 29, tail: 'sm1104-1-a04' })
    expect(KB_ACTIONS['revision.exempt']).toMatchObject({ apiNo: 30, tail: 'sm1104-1-a05' })
    expect(KB_ACTIONS['attachment.verify'].needConclusion).toBe(true)
    expect(KB_ACTIONS['attachment.retry']).toMatchObject({ apiNo: 32, tail: 'sm1105-1-a05' })
    expect(KB_ACTIONS['publication.retry']).toMatchObject({ apiNo: 33, tail: 'sm1108-1-a03' })
    expect(KB_ACTIONS['review.pass']).toMatchObject({ apiNo: 34, tail: 'sm1109-1-a01', needConclusion: true })
    expect(KB_ACTIONS['review.revise']).toMatchObject({ apiNo: 35, tail: 'sm1109-1-a02', needConclusion: false })
    expect(KB_ACTIONS['review.remove']).toMatchObject({ apiNo: 36, tail: 'sm1109-1-a03', danger: true })
    expect(KB_ACTIONS['import.retry']).toMatchObject({ apiNo: 37, tail: 'sm1110-1-a04' })
    expect(KB_ACTIONS['import.confirm']).toMatchObject({ apiNo: 38, tail: 'sm1110-1-a06', needConclusion: true })
    expect(KB_ACTIONS['feedback.claim']).toMatchObject({ apiNo: 40, resource: 'kb-feedback', tail: 'sm1116-1-a01' })
    expect('embedding.rebuild' in KB_ACTIONS).toBe(false)
    expect(Object.values(KB_ACTIONS).some((a) => a.apiNo === 39)).toBe(false)
  })
})
