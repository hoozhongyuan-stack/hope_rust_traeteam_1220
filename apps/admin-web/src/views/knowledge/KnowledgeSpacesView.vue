<script setup lang="ts">
import { computed, onMounted, reactive, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { ElMessage } from 'element-plus'
import { KB_KINDS, KB_KIND_LABELS, KB_VISIBILITY_LABELS, kbPerm, kbVisibilityOptions } from '@/lib/knowledgeCatalog'
import {
  buildSpaceRenameBody,
  cursorNavCanPrev,
  cursorNavInit,
  cursorNavNext,
  cursorNavPrev,
  cursorNavReset,
  formatKbDateTime,
  kbLabel,
  kbStateLabel,
  reviewModeOf,
  shortId,
} from '@/lib/knowledgeRules'
import {
  createKbFolder,
  createKbPolicy,
  createKbSpace,
  getKbRecord,
  getKbSpace,
  listKbRecords,
  listKbSpaces,
  renameKbSpace,
  runKbAction,
  type KbRow,
} from '@/lib/apiKnowledge'
import { useSessionStore } from '@/stores/session'
import { useKnowledgeStore } from '@/stores/knowledge'
import KbErrorAlert from '@/components/knowledge/KbErrorAlert.vue'
import StatusPill from '@/components/StatusPill.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import KbConfirmReasonDialog from '@/components/knowledge/KbConfirmReasonDialog.vue'
import SubjectPicker from '@/components/knowledge/SubjectPicker.vue'
import EmployeeSelect from '@/components/workflow/EmployeeSelect.vue'

const session = useSessionStore()
const knowledgeStore = useKnowledgeStore()
const route = useRoute()
const router = useRouter()

// ---------- 空间列表（041） ----------
const spaces = ref<KbRow[]>([])
const listLoading = ref(false)
const listError = ref<unknown>(null)
const listFilter = reactive({ active: '' })
const cursorNav = ref(cursorNavInit())
const hasMore = ref(false)
const nextCursor = ref<string | null>(null)

const selectedSpaceId = ref<string | null>(null)
const spaceDetail = ref<KbRow | null>(null)
const detailLoading = ref(false)
const detailError = ref<unknown>(null)

const isFilterEmpty = computed(() => Boolean(listFilter.active))

async function loadSpaces(reset = false) {
  if (!session.can(kbPerm(41))) return
  if (reset) cursorNav.value = cursorNavReset()
  listLoading.value = true
  listError.value = null
  try {
    const res = await listKbSpaces({ active: listFilter.active }, { limit: 20, cursor: cursorNav.value.current })
    spaces.value = res.items
    hasMore.value = res.hasMore
    nextCursor.value = res.nextCursor
  } catch (err) {
    listError.value = err
    spaces.value = []
    hasMore.value = false
  } finally {
    listLoading.value = false
  }
}

function pageNext() {
  cursorNav.value = cursorNavNext(cursorNav.value, nextCursor.value)
  void loadSpaces(false)
}
function pagePrev() {
  cursorNav.value = cursorNavPrev(cursorNav.value)
  void loadSpaces(false)
}

async function loadSpaceDetail(id: string) {
  detailLoading.value = true
  detailError.value = null
  try {
    const res = await getKbSpace(id)
    spaceDetail.value = res.data
  } catch (err) {
    spaceDetail.value = null
    detailError.value = err
  } finally {
    detailLoading.value = false
  }
}

async function selectSpace(row: KbRow | string) {
  const id = typeof row === 'string' ? row : String(row.id)
  selectedSpaceId.value = id
  policyDetail.value = null
  folderDetail.value = null
  await Promise.all([loadSpaceDetail(id), loadFolders(), loadPolicies()])
}

const spaceActive = computed(() => spaceDetail.value?.active === true)
const spaceKind = computed(() => String(spaceDetail.value?.kind || 'internal'))
const spaceMode = computed(() => reviewModeOf({ spaceReviewTemplateId: spaceDetail.value?.review_template_id as string | null }))

// ---------- 新建空间（001） ----------
const createDialogOpen = ref(false)
const createBusy = ref(false)
const createError = ref<unknown>(null)
const createForm = reactive({
  code: '',
  name: '',
  kind: 'internal' as string,
  visibility: 'internal' as string,
  owner_id: '',
  review_template_id: '',
})

watch(() => createForm.kind, (k) => {
  const opts = kbVisibilityOptions(k)
  if (!opts.includes(createForm.visibility)) createForm.visibility = opts[0] || 'internal'
})

function openCreateDialog() {
  createForm.code = ''
  createForm.name = ''
  createForm.kind = 'internal'
  createForm.visibility = 'internal'
  createForm.owner_id = session.me?.employee_id || ''
  createForm.review_template_id = ''
  createError.value = null
  createDialogOpen.value = true
}

async function submitCreateSpace() {
  createBusy.value = true
  createError.value = null
  try {
    const res = await createKbSpace({ ...createForm, review_template_id: createForm.review_template_id || null })
    createDialogOpen.value = false
    ElMessage.success('知识空间已创建')
    await loadSpaces(true)
    await selectSpace(res.data.space_id)
  } catch (err) {
    createError.value = err
  } finally {
    createBusy.value = false
  }
}

// ---------- 改名（021）与启停（022/023） ----------
const renameInput = ref('')
const renameBusy = ref(false)
const renameError = ref<unknown>(null)
const renameCompareRows = ref<Array<{ field: string; local: unknown; server: unknown }> | null>(null)

watch(spaceDetail, (d) => { renameInput.value = d ? String(d.name || '') : '' })

async function submitRename() {
  if (!spaceDetail.value) return
  renameBusy.value = true
  renameError.value = null
  renameCompareRows.value = null
  try {
    // 仅提交 {name}，不夹带任何锁定字段
    buildSpaceRenameBody(renameInput.value, String(spaceDetail.value.name || ''))
    await renameKbSpace(String(spaceDetail.value.id), renameInput.value, Number(spaceDetail.value.row_version), String(spaceDetail.value.name || ''))
    ElMessage.success('空间名称已更新（021）')
    await Promise.all([loadSpaceDetail(String(spaceDetail.value.id)), loadSpaces(false)])
  } catch (err) {
    renameError.value = err
    if (err && typeof err === 'object' && (err as { status?: number }).status === 412) {
      try {
        const latest = await getKbSpace(String(spaceDetail.value.id))
        renameCompareRows.value = [{ field: 'name', local: renameInput.value.trim(), server: latest.data.name }]
        spaceDetail.value = latest.data
      } catch { /* 由 KbErrorAlert 引导重读 */ }
    }
  } finally {
    renameBusy.value = false
  }
}

const spaceActionType = ref<'disable' | 'enable' | null>(null)
const actionBusy = ref(false)
const actionError = ref<unknown>(null)
const actionDialogOpen = computed({
  get: () => spaceActionType.value !== null,
  set: (v: boolean) => { if (!v) spaceActionType.value = null },
})

async function onSpaceActionConfirm(payload: { reason: string }) {
  if (!spaceDetail.value || !spaceActionType.value) return
  const isDisable = spaceActionType.value === 'disable'
  actionBusy.value = true
  actionError.value = null
  try {
    await runKbAction(isDisable ? 'space.disable' : 'space.enable', String(spaceDetail.value.id), { reason: payload.reason }, Number(spaceDetail.value.row_version))
    spaceActionType.value = null
    if (isDisable) {
      knowledgeStore.invalidateAll('空间已停用（022），索引同事务失效，前端清空正文缓存视图')
    }
    ElMessage.success(isDisable ? '空间已停用（022）' : '空间已启用（023）')
    await Promise.all([loadSpaceDetail(String(spaceDetail.value.id)), loadSpaces(false)])
  } catch (err) {
    spaceActionType.value = null
    actionError.value = err
    if (!isDisable || !(err && typeof err === 'object' && [401, 403, 404].includes(Number((err as { status?: number }).status)))) {
      emitRefreshAfterActionError()
    }
  } finally {
    actionBusy.value = false
  }
}

function emitRefreshAfterActionError() {
  void loadSpaceDetail(String(selectedSpaceId.value || ''))
}

watch(() => knowledgeStore.cacheEpoch, () => {
  void loadSpaces(false)
  if (selectedSpaceId.value) void loadSpaceDetail(selectedSpaceId.value)
})

// ---------- 目录（042/056/002） ----------
const activeTab = ref('overview')
const folders = ref<KbRow[]>([])
const folderLoading = ref(false)
const folderError = ref<unknown>(null)
const folderDetail = ref<KbRow | null>(null)
const folderDetailError = ref<unknown>(null)
const folderDialogOpen = ref(false)
const folderBusy = ref(false)
const folderFormError = ref<unknown>(null)
const folderForm = reactive({ title: '', parent_id: '', sort: 0 })

const folderTreeRows = computed(() => {
  const byParent = new Map<string, KbRow[]>()
  for (const f of folders.value) {
    const p = f.parent_id ? String(f.parent_id) : ''
    const arr = byParent.get(p) || []
    arr.push(f)
    byParent.set(p, arr)
  }
  const out: Array<KbRow & { depth: number }> = []
  const visit = (parent: string, depth: number) => {
    for (const f of byParent.get(parent) || []) {
      out.push({ ...f, depth })
      visit(String(f.id), depth + 1)
    }
  }
  visit('', 0)
  // 父目录不在已加载第一页内的节点兜底显示，避免丢行
  for (const f of folders.value) {
    if (!out.some((x) => x.id === f.id)) out.push({ ...f, depth: 0 })
  }
  return out
})

const folderNameMap = computed(() => {
  const m = new Map<string, string>()
  for (const f of folders.value) m.set(String(f.id), String(f.title || ''))
  return m
})

async function loadFolders() {
  if (!selectedSpaceId.value || !session.can(kbPerm(42))) return
  folderLoading.value = true
  folderError.value = null
  try {
    const res = await listKbRecords('kb-folder', { space_id: selectedSpaceId.value }, { limit: 50 })
    folders.value = res.items
  } catch (err) {
    folderError.value = err
    folders.value = []
  } finally {
    folderLoading.value = false
  }
}

async function openFolderDetail(row: KbRow) {
  folderDetail.value = null
  folderDetailError.value = null
  try {
    const res = await getKbRecord('kb-folder', String(row.id))
    folderDetail.value = res.data
  } catch (err) {
    folderDetailError.value = err
  }
}

function openFolderCreate() {
  folderForm.title = ''
  folderForm.parent_id = ''
  folderForm.sort = 0
  folderFormError.value = null
  folderDialogOpen.value = true
}

async function submitFolder() {
  if (!spaceDetail.value) return
  folderBusy.value = true
  folderFormError.value = null
  try {
    await createKbFolder(String(spaceDetail.value.id), { ...folderForm, parent_id: folderForm.parent_id || null }, Number(spaceDetail.value.row_version))
    folderDialogOpen.value = false
    ElMessage.success('目录已创建')
    // 002 会递增空间 space.row_version，必须重拉 055 后再允许下一次写操作
    await Promise.all([loadSpaceDetail(String(spaceDetail.value.id)), loadFolders()])
  } catch (err) {
    folderFormError.value = err
  } finally {
    folderBusy.value = false
  }
}

// ---------- 访问策略（047/061/003） ----------
const policies = ref<KbRow[]>([])
const policyLoading = ref(false)
const policyError = ref<unknown>(null)
const policyDetail = ref<KbRow | null>(null)
const policyDetailError = ref<unknown>(null)

const policyDialogOpen = ref(false)
const policyBusy = ref(false)
const policyFormError = ref<unknown>(null)
const policyConfirmStep = ref(false)
const subjectAvailable = ref(false)
const subjectUnavailableReason = ref('请先选择主体类型并从字典选择主体')
const policyForm = reactive({
  subject_kind: 'account',
  subject_id: '',
  effect: 'allow',
  actions: ['read'] as string[],
  folder_id: '',
  starts_at: '' as string | Date,
  ends_at: '' as string | Date,
})

function defaultStartIso(): string {
  return new Date(Date.now() + 60_000).toISOString()
}

function openPolicyCreate() {
  policyForm.subject_kind = 'account'
  policyForm.subject_id = ''
  policyForm.effect = 'allow'
  policyForm.actions = ['read']
  policyForm.folder_id = ''
  policyForm.starts_at = defaultStartIso()
  policyForm.ends_at = ''
  policyFormError.value = null
  policyConfirmStep.value = false
  policyDialogOpen.value = true
}

const canOpenPolicyConfirm = computed(() =>
  Boolean(policyForm.subject_id) && policyForm.actions.length > 0 && subjectAvailable.value && Boolean(policyForm.starts_at)
)

const policySubjectKindOptions = [
  { value: 'account', label: '员工登录账号（iam_account，realm=staff）' },
  { value: 'department', label: '部门（org_dept）' },
  { value: 'role', label: '角色（iam_role）' },
  { value: 'customer', label: '客户企业（crm_customer）' },
  { value: 'project', label: '项目（pm_project）' },
]
const actionOptions = [
  { value: 'search', label: '检索 search' }, { value: 'read', label: '阅读 read' },
  { value: 'download', label: '下载 download' }, { value: 'write', label: '编写 write' },
  { value: 'review', label: '审核 review' }, { value: 'publish', label: '发布 publish' },
  { value: 'admin', label: '管理 admin' },
]

async function loadPolicies() {
  if (!selectedSpaceId.value || !session.can(kbPerm(47))) return
  policyLoading.value = true
  policyError.value = null
  try {
    const res = await listKbRecords('kb-access', { space_id: selectedSpaceId.value }, { limit: 50 })
    policies.value = res.items
  } catch (err) {
    policyError.value = err
    policies.value = []
  } finally {
    policyLoading.value = false
  }
}

async function openPolicyDetail(row: KbRow) {
  policyDetail.value = null
  policyDetailError.value = null
  try {
    const res = await getKbRecord('kb-access', String(row.id))
    policyDetail.value = res.data
  } catch (err) {
    policyDetailError.value = err
  }
}

async function submitPolicyCreate() {
  if (!spaceDetail.value) return
  policyBusy.value = true
  policyFormError.value = null
  try {
    const endsIso = policyForm.ends_at ? policyForm.ends_at : null
    await createKbPolicy(String(spaceDetail.value.id), {
      subject_kind: policyForm.subject_kind,
      subject_id: policyForm.subject_id,
      actions: policyForm.actions,
      effect: policyForm.effect,
      starts_at: policyForm.starts_at,
      ends_at: endsIso,
      folder_id: policyForm.folder_id || null,
    }, Number(spaceDetail.value.row_version))
    policyDialogOpen.value = false
    ElMessage.success('访问策略已创建（003）')
    // 003 同样递增 space.row_version
    await Promise.all([loadSpaceDetail(String(spaceDetail.value.id)), loadPolicies()])
  } catch (err) {
    policyFormError.value = err
    policyConfirmStep.value = false
  } finally {
    policyBusy.value = false
  }
}

onMounted(async () => {
  await loadSpaces(true)
  const qSpace = route.query.space_id
  if (typeof qSpace === 'string' && qSpace) {
    await selectSpace(qSpace)
  } else if (spaces.value.length) {
    await selectSpace(spaces.value[0]!)
  }
})
</script>

<template>
  <div class="page-container kb-spaces-page" data-test="kb-spaces-page">
    <div style="display: flex; justify-content: space-between; align-items: flex-start; gap: 16px; flex-wrap: wrap">
      <div>
        <h1 style="margin: 0; font-size: 24px">知识空间与访问范围</h1>
        <p style="margin: 6px 0 0; color: var(--el-text-color-secondary); font-size: 13px">
          UI-11-01 · API-11-001/021/002/003/022/023 · 空间范围仅按主体与站点/客户对象隔离，无实体字段（TBD-101）
        </p>
      </div>
      <div style="display: flex; gap: 8px">
        <el-button :loading="listLoading" data-test="kb-space-refresh" @click="loadSpaces(false)">刷新列表</el-button>
        <el-button v-if="session.can(kbPerm(1))" type="primary" data-test="kb-space-create-open" @click="openCreateDialog">新建空间（001）</el-button>
      </div>
    </div>

    <el-alert
      v-if="spaceDetail && !spaceActive"
      type="warning"
      :closable="false"
      show-icon
      title="当前空间已停用（active=false）"
      description="该空间下条目的新建、修订、送审、策略调整与检索阅读已停止服务；前端已联动清空缓存正文视图。可在上方点击「启用空间（023）」恢复。"
      style="margin-top: 12px"
      data-test="kb-space-inactive-banner"
    />

    <div style="display: grid; grid-template-columns: minmax(280px, 340px) 1fr; gap: 16px; margin-top: 16px; align-items: start">
      <!-- 左栏：空间列表 -->
      <div class="kb-panel" style="border: 1px solid var(--el-border-color-light); border-radius: 8px; padding: 12px; background: #fff">
        <div style="display: flex; gap: 8px; align-items: center; margin-bottom: 10px">
          <span style="font-size: 13px; white-space: nowrap">启停筛选</span>
          <el-select v-model="listFilter.active" placeholder="全部" clearable style="flex: 1" data-test="kb-space-filter-active" @change="() => loadSpaces(true)">
            <el-option label="启用中（true）" value="true" />
            <el-option label="已停用（false）" value="false" />
          </el-select>
        </div>

        <KbErrorAlert
          v-if="listError"
          :error="listError"
          @refresh="() => loadSpaces(false)"
          @retry="() => loadSpaces(false)"
          @reset-cursor="() => loadSpaces(true)"
          @reset-filter="() => { listFilter.active = ''; loadSpaces(true) }"
          @close="listError = null"
        />

        <div v-if="listLoading" style="padding: 24px 0; text-align: center; color: var(--el-text-color-secondary)" data-test="kb-space-list-loading">正在加载空间列表（041）…</div>
        <div v-else-if="!spaces.length && !listError" data-test="kb-space-list-empty">
          <EmptyBlock
            :description="isFilterEmpty ? '当前筛选条件下暂无空间' : '暂无知识空间，可点击右上角「新建空间」创建'"
          />
        </div>

        <div
          v-for="s in spaces"
          :key="String(s.id)"
          class="kb-space-card"
          data-test="kb-space-item"
          :data-space-id="String(s.id)"
          :style="{
            padding: '10px 12px', border: '1px solid', borderRadius: '6px', marginBottom: '8px', cursor: 'pointer',
            borderColor: selectedSpaceId === String(s.id) ? 'var(--el-color-primary)' : 'var(--el-border-color-light)',
            background: selectedSpaceId === String(s.id) ? 'var(--el-color-primary-light-9)' : '#fff',
          }"
          @click="selectSpace(s)"
        >
          <div style="display: flex; justify-content: space-between; align-items: center; gap: 6px">
            <strong>{{ s.name }}</strong>
            <StatusPill :value="s.active ? 'active' : 'draft'" :label="s.active ? '已启用' : '已停用'" />
          </div>
          <div style="font-size: 12px; color: var(--el-text-color-secondary); margin-top: 4px">
            {{ s.code }} · {{ kbLabel(KB_KIND_LABELS, s.kind) }} · {{ reviewModeOf({ spaceReviewTemplateId: s.review_template_id as string | null }) === 'template' ? '流程驱动' : '内置审核' }}
          </div>
        </div>

        <div v-if="spaces.length || cursorNavCanPrev(cursorNav)" style="display: flex; justify-content: space-between; align-items: center; margin-top: 10px">
          <el-button size="small" :disabled="!cursorNavCanPrev(cursorNav) || listLoading" data-test="kb-space-page-prev" @click="pagePrev">上一页</el-button>
          <el-button size="small" :disabled="!hasMore || listLoading" data-test="kb-space-page-next" @click="pageNext">下一页</el-button>
        </div>
      </div>

      <!-- 右栏：选中空间详情 -->
      <div class="kb-panel" style="border: 1px solid var(--el-border-color-light); border-radius: 8px; padding: 16px; background: #fff; min-width: 0">
        <div v-if="!selectedSpaceId && !detailLoading" style="color: var(--el-text-color-secondary)" data-test="kb-space-no-selection">
          请在左侧选择一个空间查看目录、策略与复核配置。
        </div>
        <KbErrorAlert
          v-if="detailError"
          :error="detailError"
          @refresh="() => selectedSpaceId && loadSpaceDetail(selectedSpaceId)"
          @clear-hidden="selectedSpaceId = null; spaceDetail = null"
          @close="detailError = null"
        />

        <template v-if="spaceDetail">
          <div style="display: flex; justify-content: space-between; align-items: center; flex-wrap: wrap; gap: 8px">
            <div>
              <h2 style="margin: 0; font-size: 19px" data-test="kb-space-detail-title">{{ spaceDetail.name }}</h2>
              <div style="font-size: 12px; color: var(--el-text-color-secondary); margin-top: 4px">
                编码 {{ spaceDetail.code }} · ID <span style="font-family: monospace">{{ spaceDetail.id }}</span> · row_version {{ spaceDetail.row_version }}
              </div>
            </div>
            <div style="display: flex; gap: 8px">
              <el-button
                v-if="spaceActive && session.can(kbPerm(22))"
                type="danger"
                plain
                size="small"
                data-test="kb-space-disable-btn"
                @click="spaceActionType = 'disable'"
              >停用空间（022）</el-button>
              <el-button
                v-if="!spaceActive && session.can(kbPerm(23))"
                type="success"
                plain
                size="small"
                data-test="kb-space-enable-btn"
                @click="spaceActionType = 'enable'"
              >启用空间（023）</el-button>
            </div>
          </div>

          <el-alert
            v-if="spaceDetail._detailFallback"
            type="warning"
            :closable="false"
            show-icon
            style="margin-top: 10px"
            title="API-11-055 单条详情接口异常（HTTP 500），已降级使用 041 已授权列表对象"
            data-test="kb-space-055-fallback"
          >
            <div style="font-size: 12px; line-height: 1.6">
              服务端 055 返回「{{ spaceDetail._detailFallbackReason }}」<span v-if="spaceDetail._detailFallbackRequestId">（request_id：{{ spaceDetail._detailFallbackRequestId }}）</span>。
              041 列表不含的 <code>visibility</code>、<code>review_days</code>、<code>remind_days</code> 下方如实标注「未返回」，不编造默认值；名称、启停与模板等字段均来自真实 041 响应，写操作仍由服务端逐对象校验版本与状态。
            </div>
          </el-alert>

          <KbErrorAlert
            v-if="actionError"
            :error="actionError"
            style="margin-top: 10px"
            @refresh="emitRefreshAfterActionError"
            @close="actionError = null"
          />

          <el-tabs v-model="activeTab" style="margin-top: 12px">
            <el-tab-pane label="概览与复核设置" name="overview">
              <el-descriptions :column="2" border size="small">
                <el-descriptions-item label="空间类型 kind">{{ kbLabel(KB_KIND_LABELS, spaceDetail.kind) }}</el-descriptions-item>
                <el-descriptions-item label="可见范围 visibility">
                  <span data-test="kb-space-visibility">{{ spaceDetail.visibility ? `${kbLabel(KB_VISIBILITY_LABELS, String(spaceDetail.visibility))}（${spaceDetail.visibility}）` : '055 不可用，041 未返回该字段' }}</span>
                </el-descriptions-item>
                <el-descriptions-item label="负责人 owner_id（员工）"><span style="font-family: monospace">{{ spaceDetail.owner_id }}</span></el-descriptions-item>
                <el-descriptions-item label="审核模式">
                  {{ spaceMode === 'template' ? '模式 B：模板流程驱动' : '模式 A：内置审核' }}
                </el-descriptions-item>
                <el-descriptions-item label="审批模板 review_template_id">
                  <span style="font-family: monospace">{{ spaceDetail.review_template_id || '—（未绑定模板，走内置审核）' }}</span>
                </el-descriptions-item>
                <el-descriptions-item label="更新时间（UTC+8）">{{ formatKbDateTime(spaceDetail.updated_at) }}</el-descriptions-item>
              </el-descriptions>

              <el-card shadow="never" style="margin-top: 12px" data-test="kb-space-review-settings">
                <template #header><strong>周期复核设置（只读展示，不伪造可修改入口）</strong></template>
                <p style="margin: 0 0 8px">复核周期：<strong>{{ spaceDetail.review_days ?? '未返回' }}</strong><template v-if="spaceDetail.review_days !== undefined"> 自然日</template> · 提前提醒：<strong>{{ spaceDetail.remind_days ?? '未返回' }}</strong><template v-if="spaceDetail.remind_days !== undefined"> 自然日</template>{{ spaceDetail._detailFallback ? '（055 降级：041 未返回，不填默认值冒充）' : '（默认 180 天 / 7 天）' }}</p>
                <p style="margin: 0; font-size: 12px; color: var(--el-text-color-secondary); line-height: 1.6">
                  说明：按正式契约 021（PATCH /staff/records/kb-space/{id}）仅允许修改名称 name，携带 review_days、remind_days、active 或 review_template_id 将返回 409 11_021_LOCKED。
                  本页仅提交 <code>{ name }</code>；复核天数与提醒天数的变更需由模块配置治理流程处理，不在前端伪造可修改表单。
                </p>
              </el-card>

              <el-card shadow="never" style="margin-top: 12px" data-test="kb-space-rename-card">
                <template #header><strong>修改空间名称（021）</strong></template>
                <template v-if="session.can(kbPerm(21))">
                  <div style="display: flex; gap: 8px; flex-wrap: wrap">
                    <el-input v-model="renameInput" maxlength="120" show-word-limit placeholder="新空间名称（1～120 字）" style="max-width: 380px" data-test="kb-space-rename-input" />
                    <el-button type="primary" :loading="renameBusy" data-test="kb-space-rename-submit" @click="submitRename">保存名称（021）</el-button>
                  </div>
                  <KbErrorAlert
                    v-if="renameError"
                    :error="renameError"
                    :compare-rows="renameCompareRows"
                    style="margin-top: 10px"
                    @refresh="() => spaceDetail && loadSpaceDetail(String(spaceDetail.id))"

                    @discard="renameInput = String(spaceDetail?.name || ''); renameError = null"
                    @close="renameError = null"
                  />
                </template>
                <p v-else style="font-size: 13px; color: var(--el-text-color-secondary); margin: 0">当前账号无空间改名权限（api.11.021）。</p>
              </el-card>
            </el-tab-pane>

            <!-- 目录结构 -->
            <el-tab-pane label="目录结构" name="folders">
              <template v-if="session.can(kbPerm(42))">
                <div style="display: flex; justify-content: space-between; align-items: center; margin-bottom: 8px">
                  <span style="font-size: 13px; color: var(--el-text-color-secondary)">仅启用空间可新增目录；服务端未提供删除目录接口，故页面不设删除按钮。</span>
                  <el-button v-if="session.can(kbPerm(2)) && spaceActive" type="primary" size="small" data-test="kb-folder-create-open" @click="openFolderCreate">新建目录（002）</el-button>
                </div>
                <KbErrorAlert v-if="folderError" :error="folderError" @refresh="loadFolders" @close="folderError = null" />
                <div v-if="folderLoading" style="padding: 12px 0">正在加载目录…</div>
                <div v-else-if="!folderTreeRows.length" data-test="kb-folder-empty"><EmptyBlock description="该空间下暂无目录（可创建根目录）" /></div>
                <el-table v-else :data="folderTreeRows" size="small" border>
                  <el-table-column label="目录名称" min-width="200">
                    <template #default="{ row }">
                      <span :style="{ paddingLeft: `${Number(row.depth) * 18}px` }">{{ row.title }}</span>
                    </template>
                  </el-table-column>
                  <el-table-column label="父目录" min-width="120">
                    <template #default="{ row }">{{ row.parent_id ? (folderNameMap.get(String(row.parent_id)) || shortId(row.parent_id)) : '根目录' }}</template>
                  </el-table-column>
                  <el-table-column label="row_version" prop="row_version" width="100" />
                  <el-table-column label="操作" width="120">
                    <template #default="{ row }">
                      <el-button v-if="session.can(kbPerm(56))" size="small" text type="primary" data-test="kb-folder-detail-btn" @click="openFolderDetail(row)">详情（056）</el-button>
                    </template>
                  </el-table-column>
                </el-table>
                <KbErrorAlert v-if="folderDetailError" :error="folderDetailError" style="margin-top: 8px" @close="folderDetailError = null" />
                <el-card v-if="folderDetail" shadow="never" style="margin-top: 12px" data-test="kb-folder-detail">
                  <template #header><strong>目录详情（056）：{{ folderDetail.title }}</strong></template>
                  <p style="margin: 0 0 4px">ID：{{ folderDetail.id }} · sort：{{ folderDetail.sort }}</p>
                  <p style="margin: 0">created_at：{{ formatKbDateTime(folderDetail.created_at) }} · updated_at：{{ formatKbDateTime(folderDetail.updated_at) }}</p>
                </el-card>
              </template>
              <p v-else style="font-size: 13px; color: var(--el-text-color-secondary)">当前账号无目录列表权限（api.11.042），未加载目录数据。</p>
            </el-tab-pane>

            <!-- 访问策略 -->
            <el-tab-pane label="访问策略" name="policies">
              <template v-if="session.can(kbPerm(47))">
                <div style="display: flex; justify-content: space-between; align-items: center; margin-bottom: 8px">
                  <span style="font-size: 13px; color: var(--el-text-color-secondary)">deny 优先于 allow。服务端未提供删除策略接口，误配可通过新增高优先级 deny 止损或联系管理员处理。</span>
                  <el-button v-if="session.can(kbPerm(3)) && spaceActive" type="primary" size="small" data-test="kb-policy-create-open" @click="openPolicyCreate">新建策略（003）</el-button>
                </div>
                <KbErrorAlert v-if="policyError" :error="policyError" @refresh="loadPolicies" @close="policyError = null" />
                <div v-if="policyLoading" style="padding: 12px 0">正在加载访问策略…</div>
                <div v-else-if="!policies.length" data-test="kb-policy-empty"><EmptyBlock description="该空间暂无访问策略（公开/全员空间按 visibility 生效，受限空间建议配置 allow 策略）" /></div>
                <el-table v-else :data="policies" size="small" border>
                  <el-table-column label="策略 ID" min-width="130">
                    <template #default="{ row }"><span style="font-family: monospace">{{ shortId(row.id) }}</span></template>
                  </el-table-column>
                  <el-table-column label="范围目录" min-width="120">
                    <template #default="{ row }">{{ row.folder_id ? (folderNameMap.get(String(row.folder_id)) || shortId(row.folder_id)) : '整个空间' }}</template>
                  </el-table-column>
                  <el-table-column label="生效开始（UTC+8）" min-width="170">
                    <template #default="{ row }">{{ formatKbDateTime(row.starts_at) }}</template>
                  </el-table-column>
                  <el-table-column label="row_version" prop="row_version" width="100" />
                  <el-table-column label="操作" width="150">
                    <template #default="{ row }">
                      <el-button v-if="session.can(kbPerm(61))" size="small" text type="primary" data-test="kb-policy-detail-btn" @click="openPolicyDetail(row)">展开详情（061）</el-button>
                      <span v-else style="font-size: 12px; color: var(--el-text-color-secondary)">无 061 权限</span>
                    </template>
                  </el-table-column>
                </el-table>

                <KbErrorAlert v-if="policyDetailError" :error="policyDetailError" style="margin-top: 8px" @close="policyDetailError = null" />
                <el-card v-if="policyDetail" shadow="never" style="margin-top: 12px" data-test="kb-policy-detail">
                  <template #header>
                    <div style="display: flex; justify-content: space-between; align-items: center">
                      <strong>策略详情（061）· 不嵌套抽屉，原位展开</strong>
                      <el-button size="small" text @click="policyDetail = null">收起</el-button>
                    </div>
                  </template>
                  <el-descriptions :column="2" border size="small">
                    <el-descriptions-item label="主体类型 subject_kind">{{ String(policyDetail.subject_kind) }}</el-descriptions-item>
                    <el-descriptions-item label="效果 effect">
                      <el-tag :type="policyDetail.effect === 'deny' ? 'danger' : 'success'" size="small">{{ policyDetail.effect }}</el-tag>
                    </el-descriptions-item>
                    <el-descriptions-item label="主体 ID subject_id" :span="2"><span style="font-family: monospace">{{ policyDetail.subject_id }}</span></el-descriptions-item>
                    <el-descriptions-item label="动作 actions" :span="2">
                      <el-tag v-for="a in ((policyDetail.actions as string[]) || [])" :key="a" size="small" style="margin-right: 6px">{{ a }}</el-tag>
                    </el-descriptions-item>
                    <el-descriptions-item label="开始时间">{{ formatKbDateTime(policyDetail.starts_at) }}</el-descriptions-item>
                    <el-descriptions-item label="结束时间">{{ policyDetail.ends_at ? formatKbDateTime(policyDetail.ends_at) : '长期有效' }}</el-descriptions-item>
                    <el-descriptions-item label="绑定目录">{{ policyDetail.folder_id ? shortId(policyDetail.folder_id) : '空间级' }}</el-descriptions-item>
                    <el-descriptions-item label="绑定条目">{{ policyDetail.entry_id ? shortId(policyDetail.entry_id) : '全部条目' }}</el-descriptions-item>
                  </el-descriptions>
                </el-card>
              </template>
              <p v-else style="font-size: 13px; color: var(--el-text-color-secondary)">当前账号无访问策略列表权限（api.11.047），未加载策略数据。</p>
            </el-tab-pane>
          </el-tabs>
        </template>
      </div>
    </div>

    <!-- 新建空间弹窗（001） -->
    <el-dialog v-model="createDialogOpen" title="新建知识空间（001）" width="560px" :teleported="false" :close-on-click-modal="false" data-test="kb-space-create-dialog">
      <el-form label-position="top" @submit.prevent="submitCreateSpace">
        <el-form-item label="空间编码 code（1～48 位字母/数字/_/-，全局唯一，禁止传 entity_id）" required>
          <el-input v-model="createForm.code" placeholder="如 KB-DEV-OPS" maxlength="48" data-test="kb-create-code" />
        </el-form-item>
        <el-form-item label="空间名称 name（1～120 字）" required>
          <el-input v-model="createForm.name" maxlength="120" show-word-limit placeholder="如 研发与交付知识库" data-test="kb-create-name" />
        </el-form-item>
        <el-form-item label="空间类型 kind" required>
          <el-select v-model="createForm.kind" style="width: 100%" data-test="kb-create-kind">
            <el-option v-for="k in KB_KINDS" :key="k" :label="kbLabel(KB_KIND_LABELS, k)" :value="k" />
          </el-select>
        </el-form-item>
        <el-form-item label="可见范围 visibility（须与 kind 匹配）" required>
          <el-select v-model="createForm.visibility" style="width: 100%" data-test="kb-create-visibility">
            <el-option v-for="v in kbVisibilityOptions(createForm.kind)" :key="v" :label="kbLabel(KB_VISIBILITY_LABELS, v)" :value="v" />
          </el-select>
        </el-form-item>
        <el-form-item label="负责人 owner_id（在职员工 org_employee）" required>
          <EmployeeSelect v-model="createForm.owner_id" />
        </el-form-item>
        <el-form-item label="审批模板 review_template_id（可选；填写后该空间走模块 10 模板流程驱动）">
          <div style="width: 100%">
            <el-input v-model="createForm.review_template_id" placeholder="留空则走内置审核（模式 A）；或粘贴 kb_revision 模板 UUID" data-test="kb-create-review-template" />
            <p style="font-size: 12px; color: var(--el-text-color-secondary); margin: 4px 0 0">须为资源类型 kb_revision 且 active=true 的审批模板，否则服务端返回 11_001_SPACE_SCOPE。</p>
          </div>
        </el-form-item>
      </el-form>
      <KbErrorAlert v-if="createError" :error="createError" @close="createError = null" />
      <template #footer>
        <el-button @click="createDialogOpen = false">取消</el-button>
        <el-button type="primary" :loading="createBusy" data-test="kb-create-space-submit" @click="submitCreateSpace">创建空间</el-button>
      </template>
    </el-dialog>

    <!-- 新建目录弹窗（002） -->
    <el-dialog v-model="folderDialogOpen" title="新建目录（002）" width="480px" :teleported="false" :close-on-click-modal="false">
      <el-form label-position="top">
        <el-form-item label="目录名称 title（1～120 字）" required>
          <el-input v-model="folderForm.title" maxlength="120" show-word-limit data-test="kb-folder-title" />
        </el-form-item>
        <el-form-item label="父目录（可选，不选为根目录）">
          <el-select v-model="folderForm.parent_id" clearable placeholder="根目录" style="width: 100%" data-test="kb-folder-parent">
            <el-option v-for="f in folders" :key="String(f.id)" :label="String(f.title)" :value="String(f.id)" />
          </el-select>
        </el-form-item>
        <el-form-item label="排序值 sort（整数）">
          <el-input-number v-model="folderForm.sort" :min="-100000" :max="100000" data-test="kb-folder-sort" />
        </el-form-item>
      </el-form>
      <KbErrorAlert v-if="folderFormError" :error="folderFormError" @close="folderFormError = null" />
      <template #footer>
        <el-button @click="folderDialogOpen = false">取消</el-button>
        <el-button type="primary" :loading="folderBusy" data-test="kb-folder-submit" @click="submitFolder">创建目录</el-button>
      </template>
    </el-dialog>

    <!-- 新建策略弹窗（003）：两步确认 + deny 优先提示 + 不手输 UUID -->
    <el-dialog v-model="policyDialogOpen" title="新建访问策略（003）" width="600px" :teleported="false" :close-on-click-modal="false" data-test="kb-policy-create-dialog">
      <el-alert type="warning" :closable="false" show-icon title="deny 优先；误配可增配 deny 止损" description="策略一旦创建无删除接口：若误配 allow 造成越权暴露，应立即增配对应主体的 deny 策略止损（deny 优先于 allow）并联系管理员。account 主体必须是员工登录账号（realm=staff），不能填客户账号。" style="margin-bottom: 12px" />
      <el-form label-position="top">
        <el-form-item label="主体类型 subject_kind" required>
          <el-select v-model="policyForm.subject_kind" style="width: 100%" data-test="kb-policy-subject-kind">
            <el-option v-for="o in policySubjectKindOptions" :key="o.value" :label="o.label" :value="o.value" />
          </el-select>
        </el-form-item>
        <el-form-item label="策略主体（从真实字典下拉选择，不提供手输 UUID 输入框）" required>
          <SubjectPicker
            v-model="policyForm.subject_id"
            :kind="policyForm.subject_kind"
            data-test="kb-policy-subject-picker"
            @availability="(a) => { subjectAvailable = a.available; subjectUnavailableReason = a.reason }"
          />
        </el-form-item>
        <el-form-item label="策略效果 effect" required>
          <el-radio-group v-model="policyForm.effect" data-test="kb-policy-effect">
            <el-radio value="allow">允许 allow</el-radio>
            <el-radio value="deny">拒绝 deny（优先于 allow）</el-radio>
          </el-radio-group>
        </el-form-item>
        <el-form-item label="授权/限制动作 actions（闭集多选）" required>
          <el-select v-model="policyForm.actions" multiple style="width: 100%" data-test="kb-policy-actions">
            <el-option v-for="a in actionOptions" :key="a.value" :label="a.label" :value="a.value" />
          </el-select>
        </el-form-item>
        <el-form-item label="限定目录 folder_id（可选，默认整个空间）">
          <el-select v-model="policyForm.folder_id" clearable placeholder="整个空间" style="width: 100%">
            <el-option v-for="f in folders" :key="String(f.id)" :label="String(f.title)" :value="String(f.id)" />
          </el-select>
        </el-form-item>
        <div style="display: grid; grid-template-columns: 1fr 1fr; gap: 12px">
          <el-form-item label="生效开始时间 starts_at" required>
            <el-date-picker v-model="policyForm.starts_at" type="datetime" placeholder="选择开始时间" style="width: 100%" data-test="kb-policy-starts-at" />
          </el-form-item>
          <el-form-item label="失效时间 ends_at（可选，须晚于开始与当前时间）">
            <el-date-picker v-model="policyForm.ends_at" type="datetime" placeholder="长期有效" style="width: 100%" data-test="kb-policy-ends-at" />
          </el-form-item>
        </div>
      </el-form>

      <el-alert
        v-if="policyConfirmStep"
        type="error"
        :closable="false"
        style="margin-bottom: 12px"
        data-test="kb-policy-confirm-summary"
        title="请二次确认创建访问策略"
        :description="`将对【${policyForm.subject_kind} / ${shortId(policyForm.subject_id)}】${policyForm.effect === 'deny' ? '拒绝（deny 优先）' : '允许（allow）'}执行【${policyForm.actions.join(', ')}】动作。确认后立即生效。`"
      />
      <KbErrorAlert v-if="policyFormError" :error="policyFormError" @close="policyFormError = null" />

      <template #footer>
        <el-button @click="policyDialogOpen = false">取消</el-button>
        <el-button v-if="!policyConfirmStep" type="primary" :disabled="!canOpenPolicyConfirm" data-test="kb-policy-precheck-btn" @click="policyConfirmStep = true">
          下一步：确认策略影响
        </el-button>
        <template v-else>
          <el-button :disabled="policyBusy" @click="policyConfirmStep = false">返回修改</el-button>
          <el-button type="danger" :loading="policyBusy" data-test="kb-policy-submit" @click="submitPolicyCreate">确认创建策略（003）</el-button>
        </template>
      </template>
    </el-dialog>

    <KbConfirmReasonDialog
      v-model="actionDialogOpen"
      :title="spaceActionType === 'disable' ? '停用知识空间（022）' : '启用知识空间（023）'"
      :danger="spaceActionType === 'disable'"
      :loading="actionBusy"
      :object-label="spaceDetail ? `${spaceDetail.name}（${spaceDetail.code}）` : undefined"
      :impact-note="spaceActionType === 'disable' ? '停用后：① 同事务触发索引失效；② 公开/客户/员工检索与阅读立即不可访问该空间内容；③ 前端立即清空缓存正文并联动列表刷新。启停操作全部留审计。' : '启用空间要求负责人在职且绑定审批模板（若有）已有已发布版本，否则服务端返回 409 11_023_GUARD。'"
      :check-label="spaceActionType === 'disable' ? '已核对影响范围（确认停用该空间全部检索与阅读入口）' : undefined"
      :confirm-label="spaceActionType === 'disable' ? '确认停用' : '确认启用'"
      @confirm="onSpaceActionConfirm"
    />
  </div>
</template>
