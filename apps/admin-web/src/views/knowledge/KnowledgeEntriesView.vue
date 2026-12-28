<script setup lang="ts">
import { computed, onMounted, reactive, ref, watch } from 'vue'
import { useRoute } from 'vue-router'
import { ElMessage, ElMessageBox } from 'element-plus'
import { KB_ENTRY_KIND_LABELS, KB_KIND_LABELS, KB_VISIBILITY_LABELS, kbPerm } from '@/lib/knowledgeCatalog'
import {
  buildGenericScope,
  buildScopeFromForm,
  buildSideBySideDiff,
  cursorNavCanPrev,
  cursorNavInit,
  cursorNavNext,
  cursorNavPrev,
  cursorNavReset,
  diffKbLines,
  formatKbDateTime,
  isUnrestrictedScope,
  kbLabel,
  kbStateLabel,
  parseAliasesText,
  requireRowVersion,
  shortId,
} from '@/lib/knowledgeRules'
import {
  createKbEntry,
  createKbRevision,
  getKbEditorView,
  getKbRecord,
  getKbSpace,
  listKbRecords,
  listKbSpaces,
  runKbAction,
  type KbRow,
} from '@/lib/apiKnowledge'
import { useSessionStore } from '@/stores/session'
import { useKnowledgeStore } from '@/stores/knowledge'
import KbErrorAlert from '@/components/knowledge/KbErrorAlert.vue'
import StatusPill from '@/components/StatusPill.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import KbConfirmReasonDialog from '@/components/knowledge/KbConfirmReasonDialog.vue'
import KbRevisionReviewPanel from '@/components/knowledge/KbRevisionReviewPanel.vue'
import EmployeeSelect from '@/components/workflow/EmployeeSelect.vue'

const session = useSessionStore()
const knowledgeStore = useKnowledgeStore()
const route = useRoute()


const can043 = computed(() => session.can(kbPerm(43)))
const can057 = computed(() => session.can(kbPerm(57)))
const can072 = computed(() => session.can(kbPerm(72)))
const can058 = computed(() => session.can(kbPerm(58)))
const can055 = computed(() => session.can(kbPerm(55)))

// ---------- 空间与列表筛选 ----------
const spaces = ref<KbRow[]>([])
const spaceFilterOptions = computed(() => {
  const opts = spaces.value.map((s) => ({ id: String(s.id), label: `${s.name}（${kbLabel(KB_KIND_LABELS, s.kind)}）`, raw: s }))
  if (filters.space_id && !opts.some((o) => o.id === filters.space_id)) {
    opts.push({ id: filters.space_id, label: `当前空间 ${shortId(filters.space_id)}`, raw: { kind: '' } })
  }
  return opts
})
const filters = reactive({ space_id: '', state: '', entry_id_lookup: '' })
const folderOptions = ref<KbRow[]>([])
const filterFolderId = ref('')

const entries = ref<KbRow[]>([])
const entriesLoading = ref(false)
const entriesError = ref<unknown>(null)
const entriesHasMore = ref(false)
const entriesNextCursor = ref<string | null>(null)
const entryNav = ref(cursorNavInit())

async function loadSpaceDict() {
  if (!session.can(kbPerm(41))) return
  try {
    const res = await listKbSpaces({}, { limit: 100 })
    spaces.value = res.items
  } catch { spaces.value = [] }
}

async function loadEntries(reset = false) {
  if (!can043.value) return
  if (reset) entryNav.value = cursorNavReset()
  entriesLoading.value = true
  entriesError.value = null
  try {
    const res = await listKbRecords('kb-entry', {
      space_id: filters.space_id,
      folder_id: filterFolderId.value,
      state: filters.state,
    }, { limit: 20, cursor: entryNav.value.current })
    entries.value = res.items
    entriesHasMore.value = res.hasMore
    entriesNextCursor.value = res.nextCursor
  } catch (err) {
    entriesError.value = err
    entries.value = []
  } finally {
    entriesLoading.value = false
  }
}

async function loadSpaceFolders() {
  folderOptions.value = []
  filterFolderId.value = ''
  if (!filters.space_id || !session.can(kbPerm(42))) return
  try {
    const res = await listKbRecords('kb-folder', { space_id: filters.space_id }, { limit: 100 })
    folderOptions.value = res.items
  } catch { folderOptions.value = [] }
}

function onFilterChange() {
  void loadSpaceFolders()
  void loadEntries(true)
  syncRouteQuery()
}

function syncRouteQuery(extra: Record<string, string | undefined> = {}) {
  // AdminLayout 的 <router-view :key="route.fullPath#..."> 在 query 改变时会整页卸载重挂载。
  // 选中条目/修订只是深链地址镜像，用 history.replaceState 同步地址栏而不触发路由导航，避免丢失本地草稿或关闭已打开弹窗。
  const currentParams = new URLSearchParams(window.location.search)
  const nextParams = new URLSearchParams()
  currentParams.forEach((v, k) => {
    if (v) nextParams.set(k, v)
  })
  if (filters.space_id) nextParams.set('space_id', filters.space_id)
  else nextParams.delete('space_id')
  for (const [k, v] of Object.entries(extra)) {
    if (v) nextParams.set(k, v)
    else nextParams.delete(k)
  }
  const nextQs = nextParams.toString()
  const currentQs = window.location.search.replace(/^\?/, '')
  if (nextQs !== currentQs) {
    window.history.replaceState(window.history.state ?? null, '', `${route.path}${nextQs ? `?${nextQs}` : ''}${window.location.hash}`)
  }
}

// ---------- 条目详情与修订列表 ----------
const selectedEntryId = ref<string | null>(null)
const entryDetail = ref<KbRow | null>(null)
const entryDetailError = ref<unknown>(null)
const spaceMeta = ref<KbRow | null>(null)
const activePubs = ref<KbRow[]>([])
const activePubsLoaded = ref(false)

const revisions = ref<KbRow[]>([])
const revisionsLoading = ref(false)
const revisionsError = ref<unknown>(null)
const revCursor = ref<string | null>(null)
const revHasMore = ref(false)

const selectedRevisionRow = ref<KbRow | null>(null)
const revMetaDetail = ref<KbRow | null>(null)
const revMetaError = ref<unknown>(null)
const mergedRevision = computed(() => {
  if (!selectedRevisionRow.value) return null
  return { ...selectedRevisionRow.value, ...(revMetaDetail.value || {}) }
})

const currentSpaceKind = computed(() => String(spaceMeta.value?.kind || selectedSpaceFromList.value?.kind || 'internal'))
const currentSpaceActive = computed(() => {
  if (spaceMeta.value && 'active' in spaceMeta.value) return Boolean(spaceMeta.value.active)
  const s = spaces.value.find((x) => String(x.id) === String(spaceMeta.value?.id || entryDetail.value?.space_id || ''))
  if (s) return Boolean(s.active)
  return true
})
const currentSpaceTemplateId = computed(() => (spaceMeta.value?.review_template_id ? String(spaceMeta.value.review_template_id) : null))
const selectedSpaceFromList = computed(() => spaces.value.find((s) => String(s.id) === String(entryDetail.value?.space_id || filters.space_id)) || null)

const currentEntryRowVersion = computed(() => {
  if (entryDetail.value && typeof entryDetail.value.row_version === 'number') return entryDetail.value.row_version
  const fromList = entries.value.find((e) => String(e.id) === String(selectedEntryId.value))
  return fromList ? Number(fromList.row_version) : 0
})

async function loadRevisionsForEntry(entryId: string) {
  if (!session.can(kbPerm(44))) return
  revisionsLoading.value = true
  revisionsError.value = null
  try {
    const res = await listKbRecords('kb-revision', { entry_id: entryId }, { limit: 50, cursor: revCursor.value })
    revisions.value = res.items
    revHasMore.value = res.hasMore
  } catch (err) {
    revisionsError.value = err
    revisions.value = []
  } finally {
    revisionsLoading.value = false
  }
}

async function loadEntryContext(entryId: string, knownSpaceId?: string): Promise<string | undefined> {
  selectedEntryId.value = entryId
  entryDetail.value = null
  entryDetailError.value = null
  let spaceId = knownSpaceId || filters.space_id || ''
  if (can057.value) {
    try {
      const res = await getKbRecord('kb-entry', entryId)
      entryDetail.value = res.data
      spaceId = String(res.data.space_id || spaceId)
      if (spaceId) filters.space_id = spaceId
    } catch (err) {
      entryDetailError.value = err
    }
  }
  if (spaceId) {
    if (can055.value) {
      try {
        spaceMeta.value = (await getKbSpace(spaceId)).data
      } catch { spaceMeta.value = null }
    } else {
      spaceMeta.value = selectedSpaceFromList.value || ({ id: spaceId } as KbRow)
    }
    if (!filters.space_id) filters.space_id = spaceId
  }
  activePubs.value = []
  activePubsLoaded.value = false
  if (session.can(kbPerm(48))) {
    try {
      const pubs = await listKbRecords('kb-publication', { entry_id: entryId, state: 'active' }, { limit: 10 })
      activePubs.value = pubs.items
      activePubsLoaded.value = true
    } catch { activePubs.value = [] }
  }
  revCursor.value = null
  await loadRevisionsForEntry(entryId)
  return spaceId
}

// ---------- 编辑器（072 读取、005 派生草稿） ----------
const editTitle = ref('')
const editBody = ref('')
const editAliases = ref('')
const scopeGeneric = ref(true)
const loadedScopeRaw = ref<Record<string, unknown>>(buildGenericScope())
const scopeVersions = ref('')
const scopeEnvs = ref('')
const scopeModules = ref('')
const changeNote = ref('')

const loadedSourceRevisionId = ref('')
const loadedSourceEntryId = ref('')
const loadedSnapshot = ref({ title: '', body: '', aliases: '', scopeKey: '' })
const editorLoadError = ref<unknown>(null)
const editorSaveError = ref<unknown>(null)
const editorSaving = ref(false)
const editorClearedByRevoke = ref(false)
const editorClearNotice = ref('')
const editorLastSaved = ref<{ revision_id: string; revision: number; entry_id: string } | null>(null)

function snapshotKey(title: string, body: string, aliases: string, scope: Record<string, unknown>): string {
  return JSON.stringify([title, body, aliases, scope])
}

const editorDirty = computed(() => {
  const scope = currentEditorScope()
  return snapshotKey(editTitle.value, editBody.value, editAliases.value, scope) !== loadedSnapshot.value.scopeKey
    || editTitle.value !== loadedSnapshot.value.title
    || editBody.value !== loadedSnapshot.value.body
    || editAliases.value !== loadedSnapshot.value.aliases
})

function currentEditorScope(): Record<string, unknown> {
  if (scopeGeneric.value) return buildGenericScope()
  try {
    return buildScopeFromForm({
      generic: false,
      versionLabels: scopeVersions.value.split(/[,，]/).map((s) => s.trim()).filter(Boolean),
      environments: scopeEnvs.value.split(/[,，]/).map((s) => s.trim()).filter(Boolean),
      modules: scopeModules.value.split(/[,，]/).map((s) => s.trim()).filter(Boolean),
    })
  } catch {
    return { generic: false, _invalid: true }
  }
}

async function confirmLeaveEditor(): Promise<boolean> {
  if (!editorDirty.value) return true
  try {
    await ElMessageBox.confirm('当前编辑器有未保存的本地修改，切换后将丢失这些修改。确认离开？', '本地草稿未保存', {
      type: 'warning',
      confirmButtonText: '放弃修改并离开',
      cancelButtonText: '继续编辑',
    })
    return true
  } catch {
    return false
  }
}

function applyEditorContent(title: string, body: string, aliases: string[], scope: Record<string, unknown>) {
  editTitle.value = title
  editBody.value = body
  editAliases.value = (aliases || []).join(', ')
  const g = isUnrestrictedScope(scope)
  scopeGeneric.value = g
  loadedScopeRaw.value = scope || buildGenericScope()
  if (!g) {
    const rows = (scope.rows || []) as Array<Record<string, unknown>>
    scopeVersions.value = Array.from(new Set(rows.map((r) => String(r.version_label || '')).filter(Boolean))).join(', ')
    scopeEnvs.value = Array.from(new Set(rows.map((r) => String(r.environment || '')).filter(Boolean))).join(', ')
    scopeModules.value = Array.from(new Set(rows.map((r) => String(r.module || '')).filter(Boolean))).join(', ')
  } else {
    scopeVersions.value = ''
    scopeEnvs.value = ''
    scopeModules.value = ''
  }
  loadedSnapshot.value = {
    title: editTitle.value,
    body: editBody.value,
    aliases: editAliases.value,
    scopeKey: snapshotKey(editTitle.value, editBody.value, editAliases.value, currentEditorScope()),
  }
  editorClearedByRevoke.value = false
  editorClearNotice.value = ''
}

function clearEditorContentForRevoke(notice: string) {
  editTitle.value = ''
  editBody.value = ''
  editAliases.value = ''
  changeNote.value = ''
  scopeGeneric.value = true
  loadedSnapshot.value = { title: '', body: '', aliases: '', scopeKey: snapshotKey('', '', '', buildGenericScope()) }
  loadedSourceRevisionId.value = ''
  loadedSourceEntryId.value = ''
  editorClearedByRevoke.value = true
  editorClearNotice.value = notice
  editorLoadError.value = null
}

async function selectRevision(row: KbRow, skipConfirm = false): Promise<boolean> {
  if (!skipConfirm && !(await confirmLeaveEditor())) return false
  selectedRevisionRow.value = row
  revMetaDetail.value = null
  revMetaError.value = null
  editorSaveError.value = null
  changeNote.value = ''
  editorLastSaved.value = null
  const rid = String(row.id)
  const eid = String(row.entry_id || selectedEntryId.value || '')

  const tasks: Promise<void>[] = []
  if (can058.value) {
    tasks.push(
      getKbRecord('kb-revision', rid).then((res) => { revMetaDetail.value = res.data }).catch((err) => { revMetaError.value = err }),
    )
  }
  if (can072.value) {
    editorLoadError.value = null
    tasks.push(
      getKbEditorView(rid).then((res) => {
        // 只有请求仍对应当前选中修订时才写入编辑器，防止慢响应串稿
        if (String(selectedRevisionRow.value?.id) !== rid) return
        applyEditorContent(res.data.title || '', res.data.body || '', res.data.aliases || [], res.data.scope || { generic: true })
        loadedSourceRevisionId.value = rid
        loadedSourceEntryId.value = eid
      }).catch((err) => {
        if (String(selectedRevisionRow.value?.id) !== rid) return
        // 072 失败（含 409 11_072_INCOMPLETE / 404 隐藏）：绝不空值覆盖，保留本地未保存草稿
        editorLoadError.value = err
      }),
    )
  }
  await Promise.all(tasks)
  syncRouteQuery({ entry_id: eid || undefined, revision_id: rid })
  return true
}

async function selectEntry(entryOrId: KbRow | string, skipConfirm = false): Promise<boolean> {
  if (!skipConfirm && !(await confirmLeaveEditor())) return false
  const eid = typeof entryOrId === 'string' ? entryOrId : String(entryOrId.id)
  const knownSpaceId = typeof entryOrId === 'string' ? undefined : String(entryOrId.space_id || '')
  await loadEntryContext(eid, knownSpaceId)
  // 选最新已核准优先作为阅读基准，否则第一条
  const pick = revisions.value.find((r) => r.state === 'approved') || revisions.value[0] || null
  if (pick) await selectRevision(pick, true)
  else {
    selectedRevisionRow.value = null
    revMetaDetail.value = null
    clearEditorContentForRevoke('当前条目暂无可显示的修订记录。')
    editorClearedByRevoke.value = false
    editorClearNotice.value = ''
  }
  syncRouteQuery({ entry_id: eid, revision_id: selectedRevisionRow.value ? String(selectedRevisionRow.value.id) : undefined })
  return true
}

// 深链直接打开修订（无 043 权限的审核员场景）
async function openRevisionById(revisionId: string): Promise<void> {
  let entryId = typeof route.query.entry_id === 'string' ? route.query.entry_id : ''
  let synthetic: KbRow = { id: revisionId, entry_id: entryId, row_version: 1, state: 'draft', revision: 0 }
  if (can058.value) {
    try {
      const meta = (await getKbRecord('kb-revision', revisionId)).data
      entryId = String(meta.entry_id || entryId)
      synthetic = { ...synthetic, ...meta }
    } catch (err) {
      // 058 返回 404 11_058_HIDDEN（不可读）或 403 FORBIDDEN（无权限）时按不可见/拒绝处理：
      // 不伪造 synthetic 修订、不调用 072/044 兜底打开，清空本地详情与编辑器并展示不可见提示
      entryDetailError.value = err
      selectedEntryId.value = null
      selectedRevisionRow.value = null
      entryDetail.value = null
      revisions.value = []
      revMetaDetail.value = null
      clearEditorContentForRevoke('修订不存在或当前账号不可读（058），已清空本地视图。')
      editorClearedByRevoke.value = false
      editorClearNotice.value = ''
      return
    }
  }
  if (entryId) {
    await loadEntryContext(entryId)
    const found = revisions.value.find((r) => String(r.id) === revisionId)
    if (found) {
      await selectRevision(found, true)
      return
    }
  }
  if (!synthetic.entry_id) synthetic.entry_id = selectedEntryId.value || ''
  await selectRevision(synthetic, true)
  if (!revisions.value.some((r) => String(r.id) === revisionId)) {
    revisions.value = [selectedRevisionRow.value as KbRow, ...revisions.value].filter(Boolean)
  }
}

// 条目 ID 检索（供无 043 仅有 044 的角色使用）
const lookupLoading = ref(false)
const lookupError = ref<unknown>(null)
const lookupRevisions = ref<KbRow[]>([])
async function runEntryLookup() {
  lookupLoading.value = true
  lookupError.value = null
  lookupRevisions.value = []
  try {
    const eid = filters.entry_id_lookup.trim()
    if (!eid) throw new Error('请输入条目 entry_id')
    if (can043.value) {
      filters.space_id = ''
      await loadEntryContext(eid)
      const pick = revisions.value[0]
      if (pick) await selectRevision(pick, true)
      return
    }
    if (!session.can(kbPerm(44))) return
    const res = await listKbRecords('kb-revision', { entry_id: eid }, { limit: 50 })
    lookupRevisions.value = res.items
    await loadEntryContext(eid)
  } catch (err) {
    lookupError.value = err
  } finally {
    lookupLoading.value = false
  }
}

// ---------- 004 新建条目 ----------
const entryDialogOpen = ref(false)
const entryCreateBusy = ref(false)
const entryCreateError = ref<unknown>(null)
const entryForm = reactive({ space_id: '', folder_id: '', kind: 'doc', owner_id: '', title: '', body: '' })

function openEntryCreate() {
  entryForm.space_id = filters.space_id || ''
  entryForm.folder_id = filterFolderId.value || ''
  entryForm.kind = 'doc'
  entryForm.owner_id = session.me?.employee_id || ''
  entryForm.title = ''
  entryForm.body = ''
  entryCreateError.value = null
  entryDialogOpen.value = true
}

async function submitEntryCreate() {
  entryCreateBusy.value = true
  entryCreateError.value = null
  try {
    const res = await createKbEntry({
      space_id: entryForm.space_id,
      folder_id: entryForm.folder_id || null,
      kind: entryForm.kind,
      owner_id: entryForm.owner_id,
      title: entryForm.title,
      body: entryForm.body,
    })
    entryDialogOpen.value = false
    ElMessage.success('知识草稿条目已创建（004，draft 状态）')
    filters.space_id = entryForm.space_id
    await loadSpaceDict()
    await loadEntries(true)
    await selectEntry(res.data.entry_id, true)
  } catch (err) {
    entryCreateError.value = err
  } finally {
    entryCreateBusy.value = false
  }
}

// ---------- 005 派生新草稿 ----------
const effectiveSourceId = computed(() => {
  if (loadedSourceRevisionId.value && loadedSourceEntryId.value === String(selectedEntryId.value || '')) {
    return loadedSourceRevisionId.value
  }
  return selectedRevisionRow.value ? String(selectedRevisionRow.value.id) : ''
})
const entryIsDeleted = computed(() => String(entryDetail.value?.state || '') === 'deleted')
const canSaveDraft = computed(() =>
  session.can(kbPerm(5)) && Boolean(effectiveSourceId.value) && currentSpaceActive.value && !entryIsDeleted.value && !editorClearedByRevoke.value && !editorSaving.value
)

const editorStaleLocalDraft = ref<{ title: string; body: string } | null>(null)
const saveCompareRows = ref<Array<{ field: string; local: unknown; server: unknown }> | null>(null)

async function saveAsNewDraft() {
  if (!canSaveDraft.value) return
  editorSaving.value = true
  editorSaveError.value = null
  saveCompareRows.value = null
  try {
    const scope = scopeGeneric.value
      ? buildGenericScope()
      : buildScopeFromForm({
          generic: false,
          versionLabels: scopeVersions.value.split(/[,，]/).map((s) => s.trim()).filter(Boolean),
          environments: scopeEnvs.value.split(/[,，]/).map((s) => s.trim()).filter(Boolean),
          modules: scopeModules.value.split(/[,，]/).map((s) => s.trim()).filter(Boolean),
        })
    const res = await createKbRevision(String(selectedEntryId.value), {
      source_id: effectiveSourceId.value,
      title: editTitle.value,
      body: editBody.value,
      aliasesText: editAliases.value,
      scope,
      change_note: changeNote.value,
    }, requireRowVersion(currentEntryRowVersion.value))
    // 005 成功后条目 row_version 已 +1，必须重拉 057、044 与 072 获取最新版本状态
    editorStaleLocalDraft.value = null
    ElMessage.success(`已派生新草稿 V${res.data.revision}（005）`)
    if (selectedEntryId.value) {
      await loadEntryContext(selectedEntryId.value, filters.space_id)
      const target = revisions.value.find((r) => String(r.id) === res.data.revision_id)
      if (target) await selectRevision(target, true)
      else {
        changeNote.value = ''
      }
    }
    await loadEntries(false)
    // 在重拉与选中落定后再写成功提示（applyEditorContent 会清空上一轮提示，先写会被自擦除）
    editorLastSaved.value = { revision_id: res.data.revision_id, revision: res.data.revision, entry_id: String(selectedEntryId.value) }
  } catch (err) {
    editorSaveError.value = err
    const status = err && typeof err === 'object' ? Number((err as { status?: number }).status) : 0
    const code = err && typeof err === 'object' ? String((err as { code?: string }).code) : ''
    if (status === 412 || status === 428 || code === 'STALE_VERSION' || code === '11_005_REVISION_SOURCE') {
      // 保留本地输入到 editorStaleLocalDraft，供用户确认后手动重试（绝不自动重提）
      editorStaleLocalDraft.value = { title: editTitle.value, body: editBody.value }
      const submittedLocalTitle = editTitle.value
      const submittedLocalBody = editBody.value
      const localRv = currentEntryRowVersion.value
      // 只读拉取服务端最新 057 与来源修订 072 用于本地 vs 服务端对照展示，不覆盖本地编辑器内容、不修改快照基线
      try {
        const entryRes = await getKbRecord('kb-entry', String(selectedEntryId.value))
        const targetRev = String(selectedRevisionRow.value?.id || effectiveSourceId.value || '')
        let serverTitle: string | undefined
        let serverBody: string | undefined
        if (can072.value && targetRev) {
          try {
            const ed = await getKbEditorView(targetRev)
            serverTitle = String(ed.data.title ?? '')
            serverBody = String(ed.data.body ?? '')
          } catch { /* 072 不可读时 server 留 undefined 如实标「待点击加载获取」 */ }
        }
        saveCompareRows.value = [
          { field: '条目 row_version（If-Match 基准）', local: localRv, server: (entryRes.data as KbRow).row_version },
          { field: '标题 title', local: submittedLocalTitle, server: serverTitle },
          { field: '正文 body（前 120 字预览对照）', local: submittedLocalBody.slice(0, 120), server: serverBody !== undefined ? serverBody.slice(0, 120) : undefined },
        ]
      } catch {
        saveCompareRows.value = [{ field: '条目 row_version（If-Match 基准）', local: localRv, server: undefined }]
      }
    }
  } finally {
    editorSaving.value = false
  }
}

async function refreshAfterEditError() {
  // 仅重读最新详情与版本号（057/055/058/044），绝不重放 005；保留本地未保存输入与脏标记（loadedSnapshot 保持干净基线）
  if (selectedEntryId.value) {
    const localTitle = editTitle.value
    const localBody = editBody.value
    const localAliases = editAliases.value
    const localScopeGeneric = scopeGeneric.value
    const localScopeVersions = scopeVersions.value
    const localScopeEnvs = scopeEnvs.value
    const localScopeModules = scopeModules.value
    await loadEntryContext(selectedEntryId.value, filters.space_id)
    editTitle.value = localTitle
    editBody.value = localBody
    editAliases.value = localAliases
    scopeGeneric.value = localScopeGeneric
    scopeVersions.value = localScopeVersions
    scopeEnvs.value = localScopeEnvs
    scopeModules.value = localScopeModules
    editorSaveError.value = null
    editorLoadError.value = null
    changeNote.value = changeNote.value || ''
    if (currentEntryRowVersion.value && !editorDirty.value) {
      // 本地与最新服务端完全一致时才算干净（通常本地草稿不同，editorDirty 保持 true）
      loadedSnapshot.value = {
        title: editTitle.value,
        body: editBody.value,
        aliases: editAliases.value,
        scopeKey: snapshotKey(editTitle.value, editBody.value, editAliases.value, currentEditorScope()),
      }
    }
  }
}

function discardLocalAndReloadServer() {
  editorStaleLocalDraft.value = null
  editorSaveError.value = null
  if (selectedRevisionRow.value) void selectRevision(selectedRevisionRow.value, true)
}

// ---------- 附件（045/031/032） ----------
const attachments = ref<KbRow[]>([])
const attachmentsLoading = ref(false)
const attachmentError = ref<unknown>(null)

async function loadAttachments(revisionId: string) {
  if (!session.can(kbPerm(45))) return
  attachmentsLoading.value = true
  attachmentError.value = null
  try {
    const res = await listKbRecords('kb-attachment', { revision_id: revisionId }, { limit: 50 })
    attachments.value = res.items
  } catch (err) {
    attachments.value = []
    attachmentError.value = err
  } finally {
    attachmentsLoading.value = false
  }
}

watch(selectedRevisionRow, (r) => {
  attachments.value = []
  attachmentError.value = null
  if (r) void loadAttachments(String(r.id))
})

const attActionKey = ref<'attachment.verify' | 'attachment.retry' | null>(null)
const attTarget = ref<KbRow | null>(null)
const attBusy = ref(false)
const attActionError = ref<unknown>(null)
const attDialogOpen = computed({ get: () => attActionKey.value !== null, set: (v: boolean) => { if (!v) attActionKey.value = null } })

function openAttAction(key: 'attachment.verify' | 'attachment.retry', row: KbRow) {
  attActionKey.value = key
  attTarget.value = row
  attActionError.value = null
}

async function onAttActionConfirm(payload: { reason: string; conclusion: string }) {
  if (!attActionKey.value || !attTarget.value) return
  attBusy.value = true
  attActionError.value = null
  try {
    await runKbAction(attActionKey.value, String(attTarget.value.id), { reason: payload.reason, conclusion: payload.conclusion || undefined }, Number(attTarget.value.row_version))
    attActionKey.value = null
    if (selectedRevisionRow.value) await loadAttachments(String(selectedRevisionRow.value.id))
  } catch (err) {
    attActionKey.value = null
    attActionError.value = err
  } finally {
    attBusy.value = false
  }
}

// ---------- 条目状态迁移 024/025/026/027 ----------
const entryActionKey = ref<'entry.activate' | 'entry.archive' | 'entry.recycle' | 'entry.restore' | null>(null)
const entryActionBusy = ref(false)
const entryActionError = ref<unknown>(null)
const entryDialogModel = computed({ get: () => entryActionKey.value !== null, set: (v: boolean) => { if (!v) entryActionKey.value = null } })
const entryActionTitle = computed(() => {
  switch (entryActionKey.value) {
    case 'entry.activate': return '启用条目（024）'
    case 'entry.archive': return '归档条目（025）'
    case 'entry.recycle': return '回收条目（026）'
    default: return '恢复条目（027）'
  }
})
const entryActionImpact = computed(() => {
  if (entryActionKey.value === 'entry.archive') return '归档后：条目对外检索与阅读立即不可访问，相关发布被停用，前端立即清空编辑器已加载正文与跨页缓存。'
  if (entryActionKey.value === 'entry.recycle') return '回收后：条目进入回收态（deleted，无 recycle 独立存储状态），检索/阅读/发布均不可访问，前端立即清空已加载正文与缓存。'
  if (entryActionKey.value === 'entry.restore') return '恢复后状态为草稿（draft），原公开发布不会自动恢复，需重新送审与发布。'
  return '启用条目要求所属空间启用且条目已有已核准（approved）修订；后端仅将 draft/archived/deleted 状态条件更新为 active。'
})

async function onEntryActionConfirm(payload: { reason: string }) {
  if (!entryActionKey.value || !selectedEntryId.value || !entryDetail.value) return
  const key = entryActionKey.value
  entryActionBusy.value = true
  entryActionError.value = null
  try {
    await runKbAction(key, String(selectedEntryId.value), { reason: payload.reason }, requireRowVersion(Number(entryDetail.value.row_version)))
    entryActionKey.value = null
    if (key === 'entry.archive' || key === 'entry.recycle') {
      knowledgeStore.invalidateAll(key === 'entry.archive' ? '条目已归档（025），清空正文缓存' : '条目已回收（026），清空正文缓存')
      clearEditorContentForRevoke('条目已归档/回收：已加载的服务端正文、附件与缓存已清空，不再保留可读视图。')
    }
    ElMessage.success(key === 'entry.restore' ? '已恢复为草稿（draft），原发布未自动恢复' : '状态迁移已完成')
    await loadEntries(false)
    await loadEntryContext(String(selectedEntryId.value))
    if (key === 'entry.archive' || key === 'entry.recycle') {
      // 重拉 072 若仍可访问会暴露新状态正文，故归档/回收后保持清空视图，不自动回填编辑器
      editorClearedByRevoke.value = true
      editorClearNotice.value = '条目已归档/回收：已加载的服务端正文、附件与缓存已清空，不再保留可读视图。'
    } else if (revisions.value.length) {
      await selectRevision(revisions.value[0]!, true)
    }
  } catch (err) {
    entryActionKey.value = null
    entryActionError.value = err
  } finally {
    entryActionBusy.value = false
  }
}

// ---------- 审核面板回调 ----------
async function onReviewChanged() {
  const curEntry = selectedEntryId.value
  const prevRevId = selectedRevisionRow.value ? String(selectedRevisionRow.value.id) : ''
  await loadEntries(false)
  if (curEntry) {
    await loadEntryContext(curEntry)
    const found = revisions.value.find((r) => String(r.id) === prevRevId) || revisions.value[0]
    if (found) await selectRevision(found, true)
  }
}

async function onReviewRefresh() {
  // 412/428/409 后仅重读空间 055、修订 058、044、条目 057，不自动重放写操作
  if (!selectedEntryId.value) return
  await loadEntryContext(selectedEntryId.value, filters.space_id)
  if (selectedRevisionRow.value) {
    const rid = String(selectedRevisionRow.value.id)
    const found = revisions.value.find((r) => String(r.id) === rid)
    if (found) selectedRevisionRow.value = found
    if (can058.value) {
      try {
        revMetaDetail.value = (await getKbRecord('kb-revision', rid)).data
      } catch (err) { revMetaError.value = err }
    }
  }
}

// ---------- 版本对比（双栏 LCS + 同步滚动） ----------
const cmpAId = ref('')
const cmpBId = ref('')
const cmpLayout = ref<'side' | 'unified'>('side')
const cmpAState = ref<{ id: string; title: string; text: string } | null>(null)
const cmpBState = ref<{ id: string; title: string; text: string } | null>(null)
const cmpAError = ref<unknown>(null)
const cmpBError = ref<unknown>(null)
const cmpALoading = ref(false)
const cmpBLoading = ref(false)

async function loadCompareSide(side: 'A' | 'B') {
  const id = side === 'A' ? cmpAId.value : cmpBId.value
  if (!id) {
    if (side === 'A') { cmpAState.value = null; cmpAError.value = null }
    else { cmpBState.value = null; cmpBError.value = null }
    return
  }
  if (side === 'A') { cmpALoading.value = true; cmpAError.value = null; cmpAState.value = null }
  else { cmpBLoading.value = true; cmpBError.value = null; cmpBState.value = null }
  try {
    const res = await getKbEditorView(id)
    const val = { id, title: res.data.title || '', text: res.data.body || '' }
    if (side === 'A' && cmpAId.value === id) cmpAState.value = val
    if (side === 'B' && cmpBId.value === id) cmpBState.value = val
  } catch (err) {
    if (side === 'A' && cmpAId.value === id) cmpAError.value = err
    if (side === 'B' && cmpBId.value === id) cmpBError.value = err
  } finally {
    if (side === 'A') cmpALoading.value = false
    else cmpBLoading.value = false
  }
}

const diffResult = computed(() => {
  if (!cmpAState.value || !cmpBState.value || cmpAError.value || cmpBError.value) return null
  return diffKbLines(cmpAState.value.text, cmpBState.value.text)
})
const sideBySideRows = computed(() => (diffResult.value ? buildSideBySideDiff(diffResult.value.rows) : []))

const leftPaneRef = ref<HTMLElement | null>(null)
const rightPaneRef = ref<HTMLElement | null>(null)
let syncingScroll = false
function onPaneScroll(side: 'left' | 'right') {
  if (syncingScroll) return
  const src = side === 'left' ? leftPaneRef.value : rightPaneRef.value
  const dst = side === 'left' ? rightPaneRef.value : leftPaneRef.value
  if (!src || !dst) return
  syncingScroll = true
  dst.scrollTop = src.scrollTop
  dst.scrollLeft = src.scrollLeft
  requestAnimationFrame(() => { syncingScroll = false })
}

watch(() => knowledgeStore.cacheEpoch, () => {
  void loadEntries(false)
  if (selectedEntryId.value) void loadEntryContext(selectedEntryId.value)
})

onMounted(async () => {
  await loadSpaceDict()
  const qSpace = route.query.space_id
  const qEntry = route.query.entry_id
  const qRevision = route.query.revision_id
  if (typeof qSpace === 'string' && qSpace) filters.space_id = qSpace
  await loadSpaceFolders()
  if (can043.value) await loadEntries(true)

  if (typeof qRevision === 'string' && qRevision) {
    await openRevisionById(qRevision)
  } else if (typeof qEntry === 'string' && qEntry) {
    await selectEntry(qEntry, true)
  } else if (can043.value && entries.value.length) {
    await selectEntry(entries.value[0]!, true)
  }
})
</script>

<template>
  <div class="page-container kb-entries-page" data-test="kb-entries-page">
    <div style="display: flex; justify-content: space-between; align-items: flex-start; flex-wrap: wrap; gap: 12px">
      <div>
        <h1 style="margin: 0; font-size: 24px">知识编写与版本对比</h1>
        <p style="margin: 6px 0 0; color: var(--el-text-color-secondary); font-size: 13px">
          UI-11-02 · API-11-004/005/008/022-029/057/058/072 · 版本快照不可覆盖，修改经 005 派生新草稿；005 If-Match 传条目 row_version
        </p>
      </div>
      <el-button v-if="session.can(kbPerm(4))" type="primary" data-test="kb-entry-create-open" @click="openEntryCreate">新建条目（004）</el-button>
    </div>

    <div style="display: grid; grid-template-columns: minmax(260px, 320px) 1fr; gap: 16px; margin-top: 16px; align-items: start">
      <!-- 左栏：条目/修订检索 -->
      <div style="border: 1px solid var(--el-border-color-light); border-radius: 8px; padding: 12px; background: #fff">
        <template v-if="can043">
          <el-form label-position="top" size="small">
            <el-form-item label="所属空间筛选（仅本地列表 043 参数）">
              <el-select v-model="filters.space_id" clearable placeholder="全部可访问空间" data-test="kb-entry-space-filter" @change="onFilterChange">
                <el-option v-for="s in spaceFilterOptions" :key="s.id" :label="s.label" :value="s.id" />
              </el-select>
            </el-form-item>
            <el-form-item v-if="folderOptions.length" label="目录筛选">
              <el-select v-model="filterFolderId" clearable placeholder="全部目录" data-test="kb-entry-folder-filter" @change="() => loadEntries(true)">
                <el-option v-for="f in folderOptions" :key="String(f.id)" :label="String(f.title)" :value="String(f.id)" />
              </el-select>
            </el-form-item>
            <el-form-item label="条目状态">
              <el-select v-model="filters.state" clearable placeholder="全部状态" data-test="kb-entry-state-filter" @change="() => loadEntries(true)">
                <el-option label="草稿 draft" value="draft" />
                <el-option label="已启用 active" value="active" />
                <el-option label="已归档 archived" value="archived" />
                <el-option label="已回收 deleted" value="deleted" />
              </el-select>
            </el-form-item>
          </el-form>
          <KbErrorAlert
            v-if="entriesError"
            :error="entriesError"
            @refresh="() => loadEntries(false)"
            @retry="() => loadEntries(false)"
            @reset-cursor="() => loadEntries(true)"
            @reset-filter="filters.space_id = ''; filters.state = ''; loadEntries(true)"
            @close="entriesError = null"
          />
          <div v-if="entriesLoading" data-test="kb-entry-list-loading" style="padding: 16px 0">加载条目中（043）…</div>
          <div v-else-if="!entries.length && !entriesError" data-test="kb-entry-list-empty">
            <EmptyBlock description="暂无可显示的条目"  />
          </div>
          <div
            v-for="e in entries"
            :key="String(e.id)"
            data-test="kb-entry-item"
            :data-entry-id="String(e.id)"
            :style="{ padding: '8px 10px', border: '1px solid', borderRadius: '6px', marginBottom: '6px', cursor: 'pointer', borderColor: selectedEntryId === String(e.id) ? 'var(--el-color-primary)' : 'var(--el-border-color-lighter)', background: selectedEntryId === String(e.id) ? 'var(--el-color-primary-light-9)' : '#fff' }"
            @click="selectEntry(e)"
          >
            <div style="font-weight: 600; font-size: 13px">{{ e.title || shortId(e.code) }}</div>
            <div style="font-size: 12px; color: var(--el-text-color-secondary); margin-top: 3px">
              {{ kbLabel(KB_ENTRY_KIND_LABELS, e.kind) }} · {{ kbStateLabel(e.state) }} · rv={{ e.row_version }}
            </div>
          </div>
          <div style="display: flex; justify-content: space-between; margin-top: 8px">
            <el-button size="small" :disabled="!cursorNavCanPrev(entryNav) || entriesLoading" data-test="kb-entry-page-prev" @click="entryNav = cursorNavPrev(entryNav); loadEntries(false)">上一页</el-button>
            <el-button size="small" :disabled="!entriesHasMore || entriesLoading" data-test="kb-entry-page-next" @click="entryNav = cursorNavNext(entryNav, entriesNextCursor); loadEntries(false)">下一页</el-button>
          </div>
        </template>

        <!-- 无 043 有 044（如 kb_reviewer）的诚实降级 -->
        <div v-else data-test="kb-entry-lookup-degraded">
          <el-alert type="info" :closable="false" title="当前账号无条目列表权限（api.11.043）" description="支持 URL ?entry_id= 或 ?revision_id= 深链直达，或在下方输入条目 ID 读取修订列表（044）与编辑器视图（072）。" style="margin-bottom: 8px" />
          <el-input v-model="filters.entry_id_lookup" placeholder="输入条目 UUID（entry_id）" data-test="kb-entry-id-lookup" />
          <el-button type="primary" size="small" style="margin-top: 8px" :loading="lookupLoading" data-test="kb-entry-lookup-btn" @click="runEntryLookup">查询条目修订</el-button>
          <KbErrorAlert v-if="lookupError" :error="lookupError" style="margin-top: 8px" @close="lookupError = null" />
          <div v-for="r in lookupRevisions" :key="String(r.id)" style="padding: 8px 0; border-bottom: 1px solid var(--el-border-color-lighter)" data-test="kb-lookup-rev-item">
            <el-button size="small" type="primary" text @click="selectRevision(r)">打开 V{{ r.revision }}（{{ kbStateLabel(r.state) }}）</el-button>
          </div>
        </div>
      </div>

      <!-- 右栏：详情、编辑器、审核、附件与对比 -->
      <div style="min-width: 0">
        <div v-if="!selectedEntryId" style="border: 1px solid var(--el-border-color-light); border-radius: 8px; padding: 28px; background: #fff; color: var(--el-text-color-secondary)" data-test="kb-entry-no-selection">
          请在左侧选择条目，或通过 URL 携带 <code>?entry_id=...</code> / <code>?revision_id=...</code> 进入。
        </div>

        <KbErrorAlert v-if="entryDetailError && !selectedEntryId" :error="entryDetailError" style="margin-top: 12px" @clear-hidden="entryDetailError = null" @close="entryDetailError = null" />

        <template v-if="selectedEntryId">
          <div style="border: 1px solid var(--el-border-color-light); border-radius: 8px; padding: 14px 16px; background: #fff">
            <div style="display: flex; justify-content: space-between; align-items: flex-start; flex-wrap: wrap; gap: 8px">
              <div>
                <h2 style="margin: 0; font-size: 19px" data-test="kb-entry-title">
                  {{ entryDetail?.title || revisions.find((r) => String(r.id) === selectedRevisionRow?.id)?.title || '知识条目详情' }}
                </h2>
                <div style="font-size: 12px; color: var(--el-text-color-secondary); margin-top: 4px" data-test="kb-entry-meta-line">
                  entry_id：{{ selectedEntryId }} · 编码：{{ entryDetail?.code || '—' }}
                  <template v-if="entryDetail"> · 类型：{{ kbLabel(KB_ENTRY_KIND_LABELS, entryDetail.kind) }} · 状态：<StatusPill :value="String(entryDetail.state)" :label="kbStateLabel(entryDetail.state)" /> · entry.row_version：<strong data-test="kb-entry-row-version">{{ entryDetail.row_version }}</strong></template>
                  <template v-else>（当前账号无 057 条目详情权限或加载失败，展示可得字段）</template>
                </div>
              </div>
              <div style="display: flex; flex-wrap: wrap; gap: 6px" data-test="kb-entry-actions">
                <el-button
                  v-if="session.can(kbPerm(24)) && entryDetail && ['draft', 'archived', 'deleted'].includes(String(entryDetail.state))"
                  size="small" type="success" plain data-test="kb-entry-activate-btn" @click="entryActionKey = 'entry.activate'"
                >启用（024）</el-button>
                <el-button
                  v-if="session.can(kbPerm(25)) && entryDetail && String(entryDetail.state) === 'active'"
                  size="small" type="warning" plain data-test="kb-entry-archive-btn" @click="entryActionKey = 'entry.archive'"
                >归档（025）</el-button>
                <el-button
                  v-if="session.can(kbPerm(26)) && entryDetail && ['active', 'draft', 'archived'].includes(String(entryDetail.state))"
                  size="small" type="danger" plain data-test="kb-entry-recycle-btn" @click="entryActionKey = 'entry.recycle'"
                >回收（026）</el-button>
                <el-button
                  v-if="session.can(kbPerm(27)) && entryDetail && ['archived', 'deleted'].includes(String(entryDetail.state))"
                  size="small" type="primary" plain data-test="kb-entry-restore-btn" @click="entryActionKey = 'entry.restore'"
                >恢复为草稿（027）</el-button>
              </div>
            </div>

            <!-- 当前发布可见范围摘要 -->
            <div style="margin-top: 10px; padding: 8px 10px; background: var(--el-fill-color-light); border-radius: 6px; font-size: 12px; line-height: 1.7" data-test="kb-current-publish-scope">
              <div>
                当前发布可见范围：
                <strong>{{ spaceMeta ? `${kbLabel(KB_KIND_LABELS, spaceMeta.kind)} / ${kbLabel(KB_VISIBILITY_LABELS, spaceMeta.visibility)}` : `${kbLabel(KB_KIND_LABELS, currentSpaceKind)} / 可见范围未加载（无 055 权限）` }}</strong>
                <el-tag size="small" :type="currentSpaceActive ? 'success' : 'danger'" style="margin-left: 8px" data-test="kb-space-active-tag">{{ currentSpaceActive ? '空间启用中' : '空间已停用' }}</el-tag>
              </div>
              <div>
                当前生效发布（048 active）：
                <template v-if="!session.can(kbPerm(48))">当前账号无 api.11.048 权限，未查询发布记录</template>
                <template v-else-if="!activePubsLoaded">加载中…</template>
                <template v-else-if="!activePubs.length">当前无 active 生效发布（未发布或已撤回/过期）</template>
                <template v-else>{{ activePubs.length }} 条生效目标：{{ activePubs.map((p) => `${p.target_key}`).join('；') }}</template>
              </div>
            </div>

            <KbErrorAlert v-if="entryDetailError" :error="entryDetailError" style="margin-top: 8px" @refresh="() => loadEntryContext(selectedEntryId!)" @clear-hidden="clearEditorContentForRevoke('条目不可见，已清空编辑器内容。'); entryDetailError = null" @close="entryDetailError = null" />
            <KbErrorAlert v-if="entryActionError" :error="entryActionError" style="margin-top: 8px" @refresh="() => loadEntryContext(selectedEntryId!)" @close="entryActionError = null" />

            <!-- 修订版本列表（044） -->
            <div style="margin-top: 12px">
              <div style="display: flex; justify-content: space-between; align-items: center; margin-bottom: 6px">
                <strong style="font-size: 14px">版本记录（044）</strong>
                <span style="font-size: 12px; color: var(--el-text-color-secondary)">点击版本载入编辑器（072）；审核或归档操作会即时刷新状态</span>
              </div>
              <KbErrorAlert v-if="revisionsError" :error="revisionsError" @refresh="() => selectedEntryId && loadRevisionsForEntry(selectedEntryId)" @close="revisionsError = null" />
              <div v-if="revisionsLoading" style="padding: 8px 0">加载修订列表中…</div>
              <el-table v-else :data="revisions" size="small" border data-test="kb-revision-table" highlight-current-row>
                <el-table-column label="版本" width="80">
                  <template #default="{ row }">V{{ row.revision }}</template>
                </el-table-column>
                <el-table-column label="标题" min-width="160" show-overflow-tooltip>
                  <template #default="{ row }">{{ row.title }}</template>
                </el-table-column>
                <el-table-column label="状态" width="110">
                  <template #default="{ row }"><StatusPill :value="String(row.state)" :label="kbStateLabel(row.state)" /></template>
                </el-table-column>
                <el-table-column label="更新时间（UTC+8）" width="180">
                  <template #default="{ row }">{{ formatKbDateTime(row.updated_at) }}</template>
                </el-table-column>
                <el-table-column label="操作" width="200">
                  <template #default="{ row }">
                    <el-button size="small" type="primary" text data-test="kb-rev-open-btn" @click="selectRevision(row)">载入编辑</el-button>
                    <el-button size="small" text @click="cmpAId = String(row.id); loadCompareSide('A')">设为基准</el-button>
                    <el-button size="small" text @click="cmpBId = String(row.id); loadCompareSide('B')">设为对比</el-button>
                  </template>
                </el-table-column>
              </el-table>
            </div>
          </div>

          <!-- 编辑器与审核 -->
          <div style="border: 1px solid var(--el-border-color-light); border-radius: 8px; padding: 14px 16px; background: #fff; margin-top: 16px" data-test="kb-editor-card">
            <div style="display: flex; justify-content: space-between; align-items: center; flex-wrap: wrap; gap: 8px">
              <strong style="font-size: 15px">
                编辑器视图（072）· {{ editorClearedByRevoke ? '已清空' : loadedSourceRevisionId ? `来源 V${selectedRevisionRow?.revision ?? ''}（${shortId(loadedSourceRevisionId)}）` : '未加载来源版本' }}
              </strong>
              <span v-if="editorDirty" style="font-size: 12px; color: var(--el-color-warning-dark-2, #b88230)" data-test="kb-editor-dirty-tag">● 有未保存本地修改</span>
            </div>

            <el-alert
              v-if="editorClearNotice"
              type="warning"
              :closable="false"
              title="编辑器内容已清空"
              :description="editorClearNotice"
              style="margin-top: 8px"
              data-test="kb-editor-revoked-banner"
            />

            <div v-if="!can072" style="margin-top: 8px; font-size: 13px; color: var(--el-text-color-secondary)">
              当前账号无 072 编辑视图权限（api.11.072），无法载入服务端正文；下方本地输入不覆盖服务端内容。
            </div>
            <KbErrorAlert
              v-if="editorLoadError"
              :error="editorLoadError"
              style="margin-top: 8px"
              @refresh="() => selectedRevisionRow && selectRevision(selectedRevisionRow, true)"
              @close="editorLoadError = null"
            />

            <el-form label-position="top" style="margin-top: 8px" @submit.prevent>
              <el-form-item label="标题 title（≤200 字）" required>
                <el-input v-model="editTitle" maxlength="200" show-word-limit data-test="kb-edit-title" :disabled="editorClearedByRevoke" />
              </el-form-item>
              <el-form-item label="正文 body（≤60000 字；支持富文本标记，保存前不做静默删改）" required>
                <el-input v-model="editBody" type="textarea" :rows="10" maxlength="60000" show-word-limit data-test="kb-edit-body" :disabled="editorClearedByRevoke" />
              </el-form-item>
              <el-form-item label="别名 aliases（逗号/顿号/换行分隔，最多 20 个，每个 ≤100 字）">
                <el-input v-model="editAliases" placeholder="交付 SLA, 服务级别协议" data-test="kb-edit-aliases" :disabled="editorClearedByRevoke" />
              </el-form-item>
              <el-form-item label="适用范围 scope（005 必填对象；切勿传 file_ids）">
                <div style="width: 100%">
                  <el-checkbox v-model="scopeGeneric" data-test="kb-edit-scope-generic">通用范围（generic: true，适用于所有产品/版本/环境）</el-checkbox>
                  <div v-if="!scopeGeneric" style="display: grid; grid-template-columns: repeat(3, 1fr); gap: 8px; margin-top: 6px">
                    <el-input v-model="scopeVersions" placeholder="版本标签，逗号分隔（如 1.0,2.0）" data-test="kb-scope-versions" />
                    <el-input v-model="scopeEnvs" placeholder="环境，逗号分隔（如 prod,test）" data-test="kb-scope-envs" />
                    <el-input v-model="scopeModules" placeholder="模块，逗号分隔" data-test="kb-scope-modules" />
                  </div>
                  <p style="font-size: 12px; color: var(--el-text-color-secondary); margin: 4px 0 0">笛卡尔组合 ≤64 组；发布区间 release_id（min/max release）当前服务端按白名单忽略（TBD-103），不在页面承诺 release 区间生效。</p>
                </div>
              </el-form-item>
              <el-form-item label="修订说明 change_note（005 必填，1～500 字）" required>
                <el-input v-model="changeNote" maxlength="500" show-word-limit placeholder="说明本次派生修订的原因与变更点" data-test="kb-change-note" />
              </el-form-item>
            </el-form>

            <el-alert
              v-if="editorLoadError"
              type="info"
              :closable="false"
              style="margin-top: 8px"
              title="072 加载未成功：本地编辑器中的文本已原样保留，未用空值覆盖；如保存将以当前选中修订作为 source_id 派生新草稿。"
            />

            <div style="display: flex; align-items: center; flex-wrap: wrap; gap: 10px; margin-top: 10px">
              <el-button
                v-if="session.can(kbPerm(5))"
                type="primary"
                :disabled="!canSaveDraft"
                :loading="editorSaving"
                data-test="kb-save-draft-btn"
                @click="saveAsNewDraft"
              >保存为派生新草稿（005）</el-button>
              <span style="font-size: 12px; color: var(--el-text-color-secondary)">
                请求体绝不携带 file_ids（B5-BLK-02），服务端自动继承来源修订附件；If-Match 传条目 row_version（{{ currentEntryRowVersion || '未读到，需先读 057' }}）。
              </span>
            </div>

            <el-alert
              v-if="editorLastSaved"
              type="success"
              :closable="false"
              style="margin-top: 10px"
              data-test="kb-save-success-banner"
              :title="`已生成新草稿 V${editorLastSaved.revision}（state=draft，未覆盖旧修订）`"
              :description="`新 revision_id：${editorLastSaved.revision_id}。可继续在上方审核面板勾选人工核对后送审（008）。`"
            />

            <KbErrorAlert
              v-if="editorSaveError"
              :error="editorSaveError"
              :compare-rows="saveCompareRows"
              style="margin-top: 10px"
              @refresh="refreshAfterEditError"
              @discard="discardLocalAndReloadServer"
              @close="editorSaveError = null"
            />

            <!-- 058 修订元数据读取失败（如 404 11_058_HIDDEN / 403）：按现有 KbErrorAlert 模式提示 -->
            <KbErrorAlert v-if="revMetaError" :error="revMetaError" style="margin-top: 10px" @clear-hidden="revMetaDetail = null; revMetaError = null" @close="revMetaError = null" />

            <!-- 审核双轨面板 -->
            <KbRevisionReviewPanel
              :space-kind="currentSpaceKind"
              :space-active="currentSpaceActive"
              :space-review-template-id="currentSpaceTemplateId"
              :revision="mergedRevision"
              @changed="onReviewChanged"
              @refresh="onReviewRefresh"
            />
          </div>

          <!-- 附件（045/059/031/032） -->
          <div style="border: 1px solid var(--el-border-color-light); border-radius: 8px; padding: 14px 16px; background: #fff; margin-top: 16px" data-test="kb-attachments-card">
            <strong style="font-size: 15px">版本附件（045 · B5-BLK-02 基座未批，不提供上传/绑定入口）</strong>
            <p style="font-size: 12px; color: var(--el-text-color-secondary); margin: 6px 0 8px">
              上传、绑定与以 file_ids 替换版本附件全部受 B5-BLK-02 阻断（不显示可用上传按钮，也不传 file_ids）。列表如实展示核实状态；非 verified 附件会导致 008 送审被拒（11_008_KNOWLEDGE_CHECK）。
            </p>
            <div v-if="!session.can(kbPerm(45))" style="font-size: 13px; color: var(--el-text-color-secondary)">当前账号无附件列表权限（api.11.045）。</div>
            <KbErrorAlert v-if="attachmentError" :error="attachmentError" @refresh="() => selectedRevisionRow && loadAttachments(String(selectedRevisionRow.id))" @close="attachmentError = null" />
            <KbErrorAlert v-if="attActionError" :error="attActionError" @refresh="() => selectedRevisionRow && loadAttachments(String(selectedRevisionRow.id))" @close="attActionError = null" />
            <div v-if="!attachmentsLoading && !attachments.length" style="font-size: 13px; color: var(--el-text-color-secondary)">本版本无附件记录。</div>
            <el-table v-else-if="attachments.length" :data="attachments" size="small" border>
              <el-table-column label="附件标题" prop="title" min-width="140" />
              <el-table-column label="核实状态" width="130">
                <template #default="{ row }">{{ kbStateLabel(row.parse_state) }}（{{ row.parse_state }}）</template>
              </el-table-column>
              <el-table-column label="file_id" min-width="140">
                <template #default="{ row }"><span style="font-family: monospace; font-size: 12px">{{ shortId(row.file_id) }}</span></template>
              </el-table-column>
              <el-table-column label="核实说明" min-width="150">
                <template #default="{ row }">{{ row.parse_error || '—' }}</template>
              </el-table-column>
              <el-table-column label="操作" width="190">
                <template #default="{ row }">
                  <el-button
                    v-if="['parsed', 'failed'].includes(String(row.parse_state)) && session.can(kbPerm(31))"
                    size="small" type="success" plain data-test="kb-att-verify-btn" @click="openAttAction('attachment.verify', row)"
                  >核实（031）</el-button>
                  <el-button
                    v-if="String(row.parse_state) === 'failed' && session.can(kbPerm(32))"
                    size="small" type="warning" plain data-test="kb-att-retry-btn" @click="openAttAction('attachment.retry', row)"
                  >重试解析（032）</el-button>
                </template>
              </el-table-column>
            </el-table>
          </div>

          <!-- 版本对比 -->
          <div style="border: 1px solid var(--el-border-color-light); border-radius: 8px; padding: 14px 16px; background: #fff; margin-top: 16px" data-test="kb-diff-card">
            <div style="display: flex; justify-content: space-between; align-items: center; flex-wrap: wrap; gap: 8px">
              <strong style="font-size: 15px">版本对比（072 + LCS 行级 diff，双栏同步滚动）</strong>
              <el-radio-group v-model="cmpLayout" size="small" data-test="kb-diff-layout">
                <el-radio-button value="side">并排双栏</el-radio-button>
                <el-radio-button value="unified">合并视图</el-radio-button>
              </el-radio-group>
            </div>
            <div style="display: grid; grid-template-columns: 1fr 1fr; gap: 10px; margin-top: 10px">
              <div>
                <div style="font-size: 12px; margin-bottom: 4px">基准版本 A</div>
                <el-select v-model="cmpAId" placeholder="选择基准修订" filterable data-test="kb-cmp-a-select" @change="loadCompareSide('A')">
                  <el-option v-for="r in revisions" :key="String(r.id)" :label="`V${r.revision} · ${r.title} · ${kbStateLabel(r.state)}`" :value="String(r.id)" />
                </el-select>
              </div>
              <div>
                <div style="font-size: 12px; margin-bottom: 4px">对比版本 B</div>
                <el-select v-model="cmpBId" placeholder="选择对比修订" filterable data-test="kb-cmp-b-select" @change="loadCompareSide('B')">
                  <el-option v-for="r in revisions" :key="String(r.id)" :label="`V${r.revision} · ${r.title} · ${kbStateLabel(r.state)}`" :value="String(r.id)" />
                </el-select>
              </div>
            </div>

            <div v-if="cmpALoading || cmpBLoading" style="margin-top: 10px; font-size: 13px">正在读取对比版本正文（072）…</div>
            <KbErrorAlert v-if="cmpAError" :error="cmpAError" style="margin-top: 10px" @close="cmpAError = null" />
            <p v-if="cmpAError" style="font-size: 12px; color: var(--el-color-danger); margin: 0" data-test="kb-cmp-a-unreadable">基准侧（A）不可读（无权限/已隐藏），已标记不可读且不生成差异对比，绝不按空串参与 diff。</p>
            <KbErrorAlert v-if="cmpBError" :error="cmpBError" style="margin-top: 10px" @close="cmpBError = null" />
            <p v-if="cmpBError" style="font-size: 12px; color: var(--el-color-danger); margin: 0" data-test="kb-cmp-b-unreadable">对比侧（B）不可读（无权限/已隐藏），已标记不可读且不生成差异对比，绝不按空串参与 diff。</p>

            <template v-if="diffResult">
              <div style="margin: 10px 0; font-size: 12px; display: flex; gap: 12px" data-test="kb-diff-summary">
                <span style="color: #237804">新增 +{{ diffResult.added }} 行</span>
                <span style="color: #cf1322">删除 −{{ diffResult.removed }} 行</span>
                <span>未变 {{ diffResult.unchanged }} 行</span>
              </div>

              <!-- 双栏并排：两个独立滚动容器同步滚动，红删绿增 -->
              <div v-if="cmpLayout === 'side'" style="display: grid; grid-template-columns: 1fr 1fr; gap: 8px" data-test="kb-diff-side-by-side">
                <div ref="leftPaneRef" class="kb-diff-pane-left" data-test="kb-diff-pane-left" style="max-height: 380px; overflow: auto; border: 1px solid var(--el-border-color-lighter); border-radius: 4px" @scroll="onPaneScroll('left')">
                  <div
                    v-for="(row, i) in sideBySideRows"
                    :key="i"
                    :style="{ padding: '3px 8px', fontFamily: 'monospace', fontSize: '12px', minHeight: '22px', whiteSpace: 'pre-wrap', wordBreak: 'break-all', background: row.left?.kind === 'del' ? '#ffeef0' : '#fff', color: row.left?.kind === 'del' ? '#b42318' : 'inherit', textDecoration: row.left?.kind === 'del' ? 'line-through' : 'none' }"
                    :data-line-kind="row.left?.kind || 'empty'"
                  >{{ row.left ? `${row.left.no ?? ''}  ${row.left.text}` : '' }}</div>
                </div>
                <div ref="rightPaneRef" class="kb-diff-pane-right" data-test="kb-diff-pane-right" style="max-height: 380px; overflow: auto; border: 1px solid var(--el-border-color-lighter); border-radius: 4px" @scroll="onPaneScroll('right')">
                  <div
                    v-for="(row, i) in sideBySideRows"
                    :key="i"
                    :style="{ padding: '3px 8px', fontFamily: 'monospace', fontSize: '12px', minHeight: '22px', whiteSpace: 'pre-wrap', wordBreak: 'break-all', background: row.right?.kind === 'add' ? '#e7f8ee' : '#fff', color: row.right?.kind === 'add' ? '#16794c' : 'inherit' }"
                    :data-line-kind="row.right?.kind || 'empty'"
                  >{{ row.right ? `${row.right.no ?? ''}  ${row.right.text}` : '' }}</div>
                </div>
              </div>

              <!-- 合并视图 -->
              <div v-else style="max-height: 380px; overflow: auto; border: 1px solid var(--el-border-color-lighter); border-radius: 4px" data-test="kb-diff-unified">
                <div
                  v-for="(r, i) in diffResult.rows"
                  :key="i"
                  :style="{ padding: '3px 10px', fontFamily: 'monospace', fontSize: '12px', whiteSpace: 'pre-wrap', background: r.type === 'add' ? '#e7f8ee' : r.type === 'del' ? '#ffeef0' : '#fff', color: r.type === 'del' ? '#b42318' : 'inherit', textDecoration: r.type === 'del' ? 'line-through' : 'none' }"
                  :data-line-kind="r.type"
                >{{ r.type === 'add' ? '+ ' : r.type === 'del' ? '− ' : '  ' }}{{ r.text }}</div>
              </div>
            </template>
            <p v-else-if="!cmpAError && !cmpBError" style="font-size: 13px; color: var(--el-text-color-secondary); margin-top: 12px">
              请分别选择基准版本 A 与对比版本 B 生成逐行差异对比。
            </p>
          </div>
        </template>
      </div>
    </div>

    <!-- 新建条目（004） -->
    <el-dialog v-model="entryDialogOpen" title="新建知识条目（004）" width="680px" :teleported="false" :close-on-click-modal="false" data-test="kb-entry-create-dialog">
      <el-alert type="info" :closable="false" title="B5-BLK-02：新建条目不传 file_ids；创建后为 draft 草稿，需送审核准、启用条目后方可发布。" style="margin-bottom: 10px" />
      <el-form label-position="top">
        <el-form-item label="所属空间（必须启用中，且仅客户/公开/内部按权限选择）" required>
          <el-select v-model="entryForm.space_id" filterable style="width: 100%" data-test="kb-new-entry-space">
            <el-option v-for="s in spaces" :key="String(s.id)" :label="`${s.name}（${kbLabel(KB_KIND_LABELS, s.kind)}${s.active ? '' : '·已停用'}）`" :value="String(s.id)" :disabled="s.active === false" />
          </el-select>
        </el-form-item>
        <div style="display: grid; grid-template-columns: 1fr 1fr; gap: 12px">
          <el-form-item label="条目类型 kind" required>
            <el-select v-model="entryForm.kind" style="width: 100%" data-test="kb-new-entry-kind">
              <el-option label="文档 doc" value="doc" />
              <el-option label="常见问题 faq" value="faq" />
              <el-option label="操作教程 tutorial" value="tutorial" />
            </el-select>
          </el-form-item>
          <el-form-item label="负责人 owner_id（员工）" required>
            <EmployeeSelect v-model="entryForm.owner_id" />
          </el-form-item>
        </div>
        <el-form-item label="标题 title（1～200 字）" required>
          <el-input v-model="entryForm.title" maxlength="200" show-word-limit data-test="kb-new-entry-title" />
        </el-form-item>
        <el-form-item label="正文 body（1～60000 字）" required>
          <el-input v-model="entryForm.body" type="textarea" :rows="8" maxlength="60000" show-word-limit data-test="kb-new-entry-body" />
        </el-form-item>
      </el-form>
      <KbErrorAlert v-if="entryCreateError" :error="entryCreateError" @close="entryCreateError = null" />
      <template #footer>
        <el-button @click="entryDialogOpen = false">取消</el-button>
        <el-button type="primary" :loading="entryCreateBusy" data-test="kb-new-entry-submit" @click="submitEntryCreate">创建草稿条目（004）</el-button>
      </template>
    </el-dialog>

    <KbConfirmReasonDialog
      v-model="entryDialogModel"
      :title="entryActionTitle"
      :danger="entryActionKey === 'entry.archive' || entryActionKey === 'entry.recycle'"
      :loading="entryActionBusy"
      :object-label="entryDetail ? `${entryDetail.title || entryDetail.code}（当前状态 ${entryDetail.state}）` : selectedEntryId || undefined"
      :impact-note="entryActionImpact"
      :confirm-label="entryActionKey === 'entry.archive' ? '确认归档' : entryActionKey === 'entry.recycle' ? '确认回收' : '确认执行'"
      @confirm="onEntryActionConfirm"
    />

    <KbConfirmReasonDialog
      :model-value="attDialogOpen"
      :title="attActionKey === 'attachment.verify' ? '附件人工核实（031）' : '附件解析重试（032）'"
      :need-conclusion="attActionKey === 'attachment.verify'"
      :loading="attBusy"
      :object-label="attTarget ? `${attTarget.title}（parse_state=${attTarget.parse_state}）` : undefined"
      :impact-note="attActionKey === 'attachment.verify' ? '031 服务端强制要求 conclusion（1～1000 字）与 reason（1～500 字），且校验 sys_file.status=ready；B5-BLK-02 基座未批下无法在线预览原件，请勿盲目核实。' : '032 将附件状态重置为 pending 交由后台重新解析；B5-BLK-02 基座未批下解析链路可能再次失败。'"
      @update:model-value="(v: boolean) => { if (!v) attActionKey = null }"
      @confirm="onAttActionConfirm"
    />
  </div>
</template>
