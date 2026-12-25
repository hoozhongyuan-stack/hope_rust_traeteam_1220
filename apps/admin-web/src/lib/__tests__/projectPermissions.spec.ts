import { describe, expect, it } from 'vitest'
import type { MeInfo } from '@/types/api'
import { PROJECT_RULES, canProjectApi, decideProjectAction, projectApiIdOf } from '@/lib/projectPermissions'
import { hasPermission, PERMISSION_CATALOG } from '@/lib/permissions'
import { MODULE4_PAGES, MODULE4_PAGE_MAP, MODULE4_PORTAL_PAGES } from '@/lib/projectCatalog'

function meWith(perms: Array<{ api_id?: string; code?: string; resource?: string; action?: string }>): MeInfo {
  return {
    account_id: 'a',
    realm: 'staff',
    display_name: '测试',
    employee_id: 'e',
    customer_id: null,
    member_id: null,
    session_id: 's',
    site_id: null,
    primary_dept_id: 'd',
    permissions: perms.map((p) => ({
      api_id: p.api_id || '',
      code: p.code || '',
      resource: p.resource || '',
      action: p.action || '',
    })),
  } as unknown as MeInfo
}

describe('B3 S2 模块 04 权限点目录与页面清单（fail-closed）', () => {
  it('94 个 API-04 权限点全部登记（001~076 与 77~94）且资源/动作对齐后端目录', () => {
    for (let i = 1; i <= 76; i += 1) {
      const apiId = `API-04-${String(i).padStart(3, '0')}`
      const spec = PERMISSION_CATALOG.get(apiId)
      expect(spec, apiId).toBeTruthy()
      expect(spec?.resource.startsWith('pm_')).toBe(true)
      expect((spec?.action || '').length).toBeGreaterThan(0)
    }
    for (let i = 77; i <= 94; i += 1) {
      const apiId = `API-04-${i}`
      const spec = PERMISSION_CATALOG.get(apiId)
      expect(spec, apiId).toBeTruthy()
      expect(spec?.resource.startsWith('pm_')).toBe(true)
    }
    expect(PERMISSION_CATALOG.get('API-04-001')).toMatchObject({ resource: 'pm_project', action: 'create' })
    expect(PERMISSION_CATALOG.get('API-04-024')).toMatchObject({ resource: 'pm_project', action: 'sm0401-1-a03' })
    expect(PERMISSION_CATALOG.get('API-04-059')).toMatchObject({ resource: 'pm_project', action: 'list' })
    expect(PERMISSION_CATALOG.get('API-04-77')).toMatchObject({ resource: 'pm_project', action: 'read' })
    expect(PERMISSION_CATALOG.get('API-04-94')).toMatchObject({ resource: 'pm_accept_item', action: 'read' })
  })

  it('未知权限点与空会话一律拒绝', () => {
    const me = meWith([{ api_id: 'API-04-059', code: 'api.04.059', resource: 'pm_project', action: 'list' }])
    expect(hasPermission(me, 'API-04-059')).toBe(true)
    expect(hasPermission(me, 'API-04-999')).toBe(false)
    expect(hasPermission(me, 'API-04-060')).toBe(false)
    expect(hasPermission(null, 'API-04-059')).toBe(false)
  })

  it('52 条动作规则精确映射 API-04 编号并拒绝未知/无权限/已拒绝规则', () => {
    expect(PROJECT_RULES.size).toBe(52)
    expect(projectApiIdOf('pm.project.create')).toBe('API-04-001')
    expect(projectApiIdOf('pm.project.sm0401-1-a02')).toBe('API-04-023')
    expect(projectApiIdOf('pm.project.sm0401-1-a09')).toBe('API-04-029')
    expect(projectApiIdOf('pm.template.sm0404-1-a02')).toBe('API-04-031')
    expect(projectApiIdOf('pm.milestone.sm0405-1-a03')).toBe('API-04-034')
    expect(projectApiIdOf('pm.task.sm0407-1-a07')).toBe('API-04-044')
    expect(projectApiIdOf('pm.change.sm0411-1-a07')).toBe('API-04-050')
    expect(projectApiIdOf('pm.defect.sm0412-1-a04')).toBe('API-04-053')
    expect(projectApiIdOf('pm.deployment.sm0413-1-a04')).toBe('API-04-057')
    expect(projectApiIdOf('pm.acceptance.sm0415-1-a03')).toBe('API-04-058')
    expect(projectApiIdOf('not.exists')).toBe('')

    const unknown = decideProjectAction(meWith([]), 'not.exists')
    expect(unknown.allowed).toBe(false)
    expect(unknown.reason).toContain('fail-closed')

    const noMe = decideProjectAction(null, 'pm.project.create')
    expect(noMe.allowed).toBe(false)
    expect(noMe.reason).toContain('未登录')

    const me = meWith([{ api_id: 'API-04-023', code: 'api.04.023', resource: 'pm_project', action: 'sm0401-1-a02' }])
    expect(decideProjectAction(me, 'pm.project.sm0401-1-a02').allowed).toBe(true)
    expect(decideProjectAction(me, 'pm.project.sm0401-1-a02').reason).toContain('API-04-023')
    expect(decideProjectAction(me, 'pm.project.sm0401-1-a01').allowed).toBe(false)
    expect(decideProjectAction(me, 'pm.project.sm0401-1-a02', new Set(['pm.project.sm0401-1-a02'])).allowed).toBe(false)
    expect(decideProjectAction(me, 'pm.project.sm0401-1-a02', new Set(['pm.project.sm0401-1-a02'])).reason).toContain('403')

    expect(canProjectApi(me, 'API-04-023')).toBe(true)
    expect(canProjectApi(me, 'API-04-77')).toBe(false)
    expect(canProjectApi(null, 'API-04-023')).toBe(false)
    expect(canProjectApi(me, '')).toBe(false)
  })

  it('模块 04 页面清单 8 个员工页 + 3 个客户页与路由/权限对齐', () => {
    expect(MODULE4_PAGES.map((p) => p.uiCode)).toEqual([
      'UI-04-01',
      'UI-04-02',
      'UI-04-03',
      'UI-04-04',
      'UI-04-05',
      'UI-04-06',
      'UI-04-07',
      'UI-04-08',
    ])
    expect(new Set(MODULE4_PAGES.map((p) => p.path)).size).toBe(8)
    expect(MODULE4_PAGES.map((p) => p.perm)).toEqual([
      'API-04-059',
      'API-04-063',
      'API-04-064',
      'API-04-067',
      'API-04-068',
      'API-04-069',
      'API-04-071',
      'API-04-073',
    ])
    expect(MODULE4_PAGE_MAP.get('UI-04-08')?.path).toBe('/project/acceptances')
    expect(MODULE4_PAGES.every((p) => p.domain === '模块 04 项目交付')).toBe(true)
    expect(MODULE4_PORTAL_PAGES.map((p) => p.uiCode)).toEqual(['UI-04-09', 'UI-04-10', 'UI-04-11'])
    expect(MODULE4_PORTAL_PAGES.map((p) => p.perm)).toEqual(['api.04.012', 'api.04.014', 'api.04.016'])
    expect(MODULE4_PORTAL_PAGES.every((p) => p.path.startsWith('/portal/'))).toBe(true)
  })
})
