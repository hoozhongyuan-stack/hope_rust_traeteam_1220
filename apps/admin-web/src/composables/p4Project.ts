import { ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { useSessionStore } from '@/stores/session'
import { pmApi } from '@/lib/apiProject'
import { str, type Row } from '@/lib/b2Types'
import { projectErrText } from '@/lib/projectLogic'

/** 模块 04 页面共用项目上下文：加载可见项目列表、按 project_id 取项目详情、写后刷新。 */
export function useP4Project() {
  const session = useSessionStore()
  const route = useRoute()
  const router = useRouter()

  const projects = ref<Row[]>([])
  const projectId = ref('')
  const project = ref<Row | null>(null)
  const projectsError = ref<unknown>(null)
  const projectError = ref('')
  const loadingList = ref(false)
  const loadingProject = ref(false)

  const canListProjects = () => session.can('API-04-059')
  const canReadProject = () => session.can('API-04-077')

  async function loadProjects(): Promise<void> {
    projectsError.value = null
    if (!canListProjects()) {
      projects.value = []
      return
    }
    loadingList.value = true
    try {
      const res = await pmApi.listProjects({ limit: 50 })
      projects.value = res.items
    } catch (err) {
      projectsError.value = err
      projects.value = []
    } finally {
      loadingList.value = false
    }
  }

  async function selectProject(id: string): Promise<void> {
    projectId.value = id
    projectError.value = ''
    if (!id) {
      project.value = null
      return
    }
    loadingProject.value = true
    try {
      if (canReadProject()) {
        project.value = await pmApi.getProject(id)
      } else {
        project.value = projects.value.find((p) => str(p, 'id') === id) || null
        if (!project.value) projectError.value = '当前账号缺少 API-04-077（项目详情读取），且该项目不在可见列表内。'
      }
    } catch (err) {
      project.value = projects.value.find((p) => str(p, 'id') === id) || null
      projectError.value = projectErrText(err)
    } finally {
      loadingProject.value = false
    }
  }

  async function refreshProject(): Promise<void> {
    if (projectId.value) await selectProject(projectId.value)
  }

  async function initProject(): Promise<void> {
    const q = typeof route.query.project_id === 'string' ? route.query.project_id.trim() : ''
    await loadProjects()
    const initial = q || (projects.value[0] ? str(projects.value[0], 'id') : '')
    await selectProject(initial)
    if (initial && q !== initial) {
      await router.replace({ query: { ...route.query, project_id: initial } }).catch(() => {})
    }
  }

  function pickProject(id: string): void {
    if (!id) {
      void router.replace({ query: { ...route.query, project_id: undefined } }).catch(() => {})
      void selectProject('')
      return
    }
    void router.replace({ query: { ...route.query, project_id: id } }).catch(() => {})
    void selectProject(id)
  }

  return {
    projects,
    projectId,
    project,
    projectsError,
    projectError,
    loadingList,
    loadingProject,
    canListProjects,
    canReadProject,
    loadProjects,
    selectProject,
    refreshProject,
    initProject,
    pickProject,
  }
}
