<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { useRoute } from 'vue-router'
import { ElMessage } from 'element-plus'
import { useSessionStore } from '@/stores/session'
import {
  getWfAction,
  getWfCc,
  getWfPause,
  listMyWfCc,
  listWfActions,
  listWfApprovalsByObject,
  listWfCcs,
  listWfPauses,
  markWfCcRead,
} from '@/lib/apiWorkflow'
import {
  APPROVAL_RESOURCE_SPECS,
  WF_INSTANCE_STATE_META,
  WF_PAUSE_KIND_LABELS,
  metaOf,
  wfPerm,
} from '@/lib/workflowCatalog'
import {
  actionDisplayLabel,
  ccReadStateOf,
  cursorNavCanPrev,
  cursorNavInit,
  cursorNavNext,
  cursorNavPrev,
  cursorNavReset,
  formatDateTime,
  isUuid,
  objLabel,
  pauseKindLabel,
  shortUuid,
  toErrorLike,
  type CursorNav,
} from '@/lib/workflowRules'
import WfErrorAlert from '@/components/workflow/WfErrorAlert.vue'
import WfTag from '@/components/workflow/WfTag.vue'
import WfSmPanel from '@/components/workflow/WfSmPanel.vue'

const route = useRoute()
const session = useSessionStore()
const can = (code: string) => session.can(code)

const activeTab = ref('cc')

// ---------- 抄送列表：054 本人抄送 / 033 抄送记录列表 ----------
const ccSource = ref<'mine' | 'records'>(can(wfPerm(54)) ? 'mine' : 'records')
const ccReadFilter = ref<'' | 'true' | 'false'>('')
const ccFilters = reactive({ instance_id: '', recipient_id: '' })
const ccLoading = ref(false)
const ccError = ref<unknown>(null)
const ccRows = ref<Array<Record<string, unknown>>>([])
const ccHasMore = ref(false)
const ccCursor = ref<string | null>(null)
const ccNav = ref<CursorNav>(cursorNavInit())
const selectedCcId = ref('')

const ccErrorIsHidden = computed(() => {
  const c = toErrorLike(ccError.value)
  return c.status === 404 || c.code.endsWith('_HIDDEN')
})

async function loadCcList(reset = false) {
  if (reset) {
    ccNav.value = cursorNavReset()
    ccCursor.value = null
  }
  ccLoading.value = true
  ccError.value = null
  try {
    if (ccSource.value === 'mine') {
      if (!can(wfPerm(54))) {
        ccRows.value = []
        return
      }
      const res = await listMyWfCc({ read: ccReadFilter.value || undefined }, { limit: 20, cursor: ccCursor.value })
      ccRows.value = res.items
      ccHasMore.value = res.hasMore
      ccCursor.value = res.nextCursor
    } else {
      if (!can(wfPerm(33))) {
        ccRows.value = []
        return
      }
      const f: Record<string, unknown> = {}
      if (ccReadFilter.value) f.read = ccReadFilter.value === 'true'
      if (ccFilters.instance_id.trim()) f.instance_id = ccFilters.instance_id.trim()
      if (ccFilters.recipient_id.trim()) f.recipient_id = ccFilters.recipient_id.trim()
      const res = await listWfCcs(f, { limit: 20, cursor: ccCursor.value })
      ccRows.value = res.items
      ccHasMore.value = res.hasMore
      ccCursor.value = res.nextCursor
    }
  } catch (e) {
    ccError.value = e
  } finally {
    ccLoading.value = false
  }
}

function ccNext() {
  if (!ccHasMore.value || !ccCursor.value) return
  ccNav.value = cursorNavNext(ccNav.value, ccCursor.value)
  ccCursor.value = ccNav.value.current
  void loadCcList(false)
}
function ccPrev() {
  ccNav.value = cursorNavPrev(ccNav.value)
  ccCursor.value = ccNav.value.current
  void loadCcList(false)
}

// ---------- 抄送详情（047）与标记已读（055） ----------
const ccDetail = ref<Record<string, unknown> | null>(null)
const ccDetailError = ref<unknown>(null)
const ccDetailLoading = ref(false)

const autoMarkRead = ref(false)

async function openCcDetail(row: Record<string, unknown>) {
  selectedCcId.value = String(row.id)
  ccDetail.value = { ...row }
  ccDetailError.value = null
  if (can(wfPerm(47))) {
    ccDetailLoading.value = true
    try {
      const res = await getWfCc(String(row.id))
      ccDetail.value = res.data
    } catch (e) {
      ccDetailError.value = e
      const err = toErrorLike(e)
      // 047 404 HIDDEN：关闭详情、清空选中态（不保留旧正文）
      if (err.status === 404 || err.code.endsWith('_HIDDEN')) {
        ccDetail.value = null
      }
    } finally {
      ccDetailLoading.value = false
    }
  }
  // 可选「打开详情自动标记已读」（默认关闭防误写；055 仅写 read_at，绝不写 wf_action、不触发 007）
  if (autoMarkRead.value && can(wfPerm(55)) && ccDetail.value && ccReadStateOf(ccDetail.value) !== 'read') {
    await markRead(ccDetail.value)
  }
}

const readMarkingId = ref('')
const markReadError = ref<unknown>(null)

async function markRead(row: Record<string, unknown>) {
  if (readMarkingId.value || ccReadStateOf(row) === 'read') return
  readMarkingId.value = String(row.id)
  markReadError.value = null
  try {
    const res = await markWfCcRead(String(row.id), Number(row.row_version || 1))
    ElMessage.success('抄送已标记为已读（首次 read_at 已原子记录；不代表审批同意）')
    // 用服务端返回更新本地选中详情与列表行（不伪造本地时钟时间）
    const updated = res.data
    ccRows.value = ccRows.value.map((r) => (String(r.id) === String(row.id) ? { ...r, ...updated, read_at: updated.read_at || r.read_at || null, read_state: 'read' } : r))
    if (String(ccDetail.value?.id || '') === String(row.id)) {
      ccDetail.value = { ...ccDetail.value, ...updated, read_state: 'read' }
    }
    if (ccReadFilter.value === 'false') {
      await loadCcList(false)
    }
  } catch (e) {
    markReadError.value = e
  } finally {
    readMarkingId.value = ''
  }
}

function inspectCcInstance(row: Record<string, unknown>) {
  const iid = String(row.instance_id || '')
  if (!iid) return
  trackInstanceId.value = iid
  activeTab.value = 'track'
  void loadTrackData()
}

// ---------- 动作时间线（031/045）与异常时段（034/048） ----------
const trackInstanceId = ref('')
const actionFilter = ref('')
const clientActionKw = ref('')
const pauseKindFilter = ref('')
const trackLoading = ref(false)
const trackError = ref<unknown>(null)
const actionRows = ref<Array<Record<string, unknown>>>([])
const pauseRows = ref<Array<Record<string, unknown>>>([])

async function loadTrackData() {
  const iid = trackInstanceId.value.trim()
  if (!isUuid(iid)) {
    trackError.value = Object.assign(new Error('请填写合法的审批实例 instance_id（UUID）以加载轨迹'), { code: 'INVALID_FIELD', status: 422 })
    return
  }
  trackLoading.value = true
  trackError.value = null
  try {
    const jobs: Promise<void>[] = []
    if (can(wfPerm(31))) {
      jobs.push(listWfActions({ instance_id: iid, ...(actionFilter.value.trim() ? { action: actionFilter.value.trim() } : {}) }, { limit: 100 }).then((r) => { actionRows.value = r.items }, (e) => { trackError.value = e }))
    } else {
      actionRows.value = []
    }
    if (can(wfPerm(34))) {
      jobs.push(listWfPauses({ instance_id: iid, ...(pauseKindFilter.value ? { kind: pauseKindFilter.value } : {}) }, { limit: 100 }).then((r) => { pauseRows.value = r.items }, (e) => { trackError.value = e }))
    } else {
      pauseRows.value = []
    }
    await Promise.all(jobs)
  } finally {
    trackLoading.value = false
  }
}

const timelineOrder = ref<'asc' | 'desc'>('asc')
const filteredActions = computed(() => {
  const kw = clientActionKw.value.trim().toLowerCase()
  const base = !kw ? [...actionRows.value] : actionRows.value.filter((r) => `${r.action || ''} ${r.opinion || ''} ${r.actor_id || ''}`.toLowerCase().includes(kw))
  return base.sort((a, b) => {
    const ta = String(a.happened_at || a.created_at || '')
    const tb = String(b.happened_at || b.created_at || '')
    const cmp = ta === tb ? String(a.id).localeCompare(String(b.id)) : ta.localeCompare(tb)
    return timelineOrder.value === 'asc' ? cmp : -cmp
  })
})

// 动作详情（045）/ 异常时段详情（048）
const detailDrawerVisible = ref(false)
const detailDrawerTitle = ref('')
const detailDrawerData = ref<Record<string, unknown> | null>(null)
const detailDrawerError = ref<unknown>(null)
const detailDrawerLoading = ref(false)

async function openRecordDetail(kind: 'action' | 'pause' | 'cc', id: string) {
  detailDrawerVisible.value = true
  detailDrawerData.value = null
  detailDrawerError.value = null
  detailDrawerLoading.value = true
  detailDrawerTitle.value = kind === 'action' ? '动作详情（API-10-045）' : kind === 'pause' ? '异常时段详情（API-10-048）' : '抄送详情（API-10-047）'
  try {
    const res = kind === 'action' ? await getWfAction(id) : kind === 'pause' ? await getWfPause(id) : await getWfCc(id)
    detailDrawerData.value = res.data
  } catch (e) {
    detailDrawerError.value = e
  } finally {
    detailDrawerLoading.value = false
  }
}

function changedKeys(v: unknown): string[] {
  if (!v || typeof v !== 'object' || Array.isArray(v)) return []
  return Object.keys(v as Record<string, unknown>)
}

// ---------- 按原单查审批（056） ----------
const objQuery = reactive({ resource: 'ct_version', object_id: '' })
const objLoading = ref(false)
const objError = ref<unknown>(null)
const objRows = ref<Array<Record<string, unknown>>>([])
const objHasMore = ref(false)
const objCursor = ref<string | null>(null)
const objNav = ref<CursorNav>(cursorNavInit())

async function queryByObject(reset = true) {
  if (reset) {
    objNav.value = cursorNavReset()
    objCursor.value = null
  }
  if (!isUuid(objQuery.object_id.trim())) {
    objError.value = Object.assign(new Error('原单 object_id 须为合法 UUID'), { code: 'INVALID_FIELD', status: 422 })
    return
  }
  objLoading.value = true
  objError.value = null
  try {
    const res = await listWfApprovalsByObject(objQuery.resource, objQuery.object_id.trim(), { limit: 20, cursor: objCursor.value })
    objRows.value = res.items
    objHasMore.value = res.hasMore
    objCursor.value = res.nextCursor
  } catch (e) {
    objError.value = e
  } finally {
    objLoading.value = false
  }
}

function traceObjInstance(row: Record<string, unknown>) {
  trackInstanceId.value = String(row.id || '')
  activeTab.value = 'track'
  void loadTrackData()
}

onMounted(async () => {
  const qCc = typeof route.query.cc_id === 'string' ? route.query.cc_id.trim() : ''
  const qInst = typeof route.query.instance_id === 'string' ? route.query.instance_id.trim() : ''
  if (isUuid(qInst)) {
    trackInstanceId.value = qInst
  }
  await loadCcList(true)
  if (isUuid(qCc)) {
    const hit = ccRows.value.find((r) => String(r.id || r.cc_id) === qCc)
    if (hit) {
      await openCcDetail(hit)
    } else if (can(wfPerm(47))) {
      await openCcDetail({ id: qCc })
    }
  } else if (isUuid(qInst)) {
    activeTab.value = 'track'
    await loadTrackData()
  }
})
</script>

<template>
  <div class="page" data-ui-code="UI-10-07" data-test="ui-10-07">
    <div class="page-header">
      <div>
        <h2>抄送与审批追踪 <el-tag size="small" effect="plain" type="info">UI-10-07</el-tag></h2>
        <p class="muted">抄送 054/033/055 · 详情 047 · 动作时间线 031/045 · 异常时段 034/048 · 原单进度追踪 056</p>
      </div>
      <div class="header-actions">
        <el-button size="small" @click="activeTab === 'cc' ? loadCcList(true) : activeTab === 'track' ? loadTrackData() : queryByObject(true)">刷新当前页签</el-button>
      </div>
    </div>

    <el-tabs v-model="activeTab" type="border-card">
      <!-- Tab 1 抄送 -->
      <el-tab-pane label="我的抄送与抄送列表（54 / 33 / 55 / 047）" name="cc">
        <div class="cc-toolbar mb12">
          <el-radio-group v-model="ccSource" size="small" @change="() => loadCcList(true)">
            <el-radio-button v-if="can('api.10.054')" value="mine">本人抄送 054（list_me）</el-radio-button>
            <el-radio-button v-if="can('api.10.033')" value="records">抄送记录列表 033</el-radio-button>
          </el-radio-group>
          <el-select v-model="ccReadFilter" size="small" style="width: 170px" @change="loadCcList(true)">
            <el-option label="全部已读状态" value="" />
            <el-option label="未读（read=false）" value="false" />
            <el-option label="已读（read=true）" value="true" />
          </el-select>
          <template v-if="ccSource === 'records'">
            <el-input v-model="ccFilters.instance_id" size="small" placeholder="instance_id UUID（服务端筛选）" style="width: 260px" clearable @keyup.enter="loadCcList(true)" />
            <el-input v-model="ccFilters.recipient_id" size="small" placeholder="recipient_id UUID（服务端筛选）" style="width: 260px" clearable @keyup.enter="loadCcList(true)" />
          </template>
          <el-button size="small" type="primary" @click="loadCcList(true)">查询</el-button>
          <el-checkbox v-if="can('api.10.055')" v-model="autoMarkRead" size="small" data-test="auto-mark-read-switch">打开详情自动标记已读</el-checkbox>
          <span class="small muted">标记已读仅表示您已查看通知，不代表已审批同意；也不会写入 wf_action 或触发 007</span>
        </div>

        <WfErrorAlert v-if="ccError" :error="ccError" @close="ccError = null" @refresh="loadCcList(true)" @reset-cursor="loadCcList(true)" @reset-filter="ccReadFilter = ''; ccFilters.instance_id = ''; ccFilters.recipient_id = ''; loadCcList(true)" />
        <WfErrorAlert v-if="markReadError" :error="markReadError" @close="markReadError = null" @refresh="loadCcList(true)" />

        <div class="cc-grid" v-loading="ccLoading">
          <el-card shadow="never">
            <el-table :data="ccRows" size="small" border row-key="id" :current-row-key="selectedCcId" highlight-current-row empty-text="暂无抄送消息（抄送由审批流程配置或催办/知会触发产生）" @row-click="openCcDetail">
              <el-table-column label="实例 / 抄送 ID" min-width="135">
                <template #default="{ row }">
                  <div class="small">实例 <code>{{ shortUuid(row.instance_id) }}</code></div>
                  <div class="small muted">cc <code>{{ shortUuid(row.id) }}</code></div>
                </template>
              </el-table-column>
              <el-table-column label="已读状态（派生）" width="115">
                <template #default="{ row }">
                  <WfTag :label="ccReadStateOf(row) === 'read' ? '已读' : '未读'" :type="ccReadStateOf(row) === 'read' ? 'success' : 'warning'" :code="ccReadStateOf(row)" />
                </template>
              </el-table-column>
              <el-table-column label="发送 / 已读时间" min-width="165">
                <template #default="{ row }">
                  <div class="small">发送：{{ formatDateTime(row.sent_at) }}</div>
                  <div class="small muted">已读：{{ formatDateTime(row.read_at) }}</div>
                </template>
              </el-table-column>
              <el-table-column label="操作" min-width="240" fixed="right">
                <template #default="{ row }">
                  <div class="btn-group">
                    <el-button size="small" text type="primary" @click.stop="openCcDetail(row)">查看详情</el-button>
                    <el-tooltip :disabled="ccReadStateOf(row) !== 'read'" content="已读状态只读（首次 read_at 不可改写）" placement="top">
                      <span>
                        <el-button
                          v-if="can('api.10.055')"
                          size="small"
                          text
                          type="warning"
                          :disabled="ccReadStateOf(row) === 'read' || readMarkingId === String(row.id)"
                          :loading="readMarkingId === String(row.id)"
                          data-test="btn-mark-cc-read"
                          @click.stop="markRead(row)"
                        >{{ ccReadStateOf(row) === 'read' ? '已读（只读）' : '标记已读 055' }}</el-button>
                      </span>
                    </el-tooltip>
                    <el-button size="small" text type="success" @click.stop="inspectCcInstance(row)">关联进度</el-button>
                  </div>
                </template>
              </el-table-column>
            </el-table>
            <div class="pager-bar mt8">
              <el-button size="small" :disabled="!cursorNavCanPrev(ccNav) || ccLoading" @click="ccPrev">上一页</el-button>
              <el-button size="small" :disabled="!ccHasMore || !ccCursor || ccLoading" @click="ccNext">下一页</el-button>
            </div>
          </el-card>

          <el-card shadow="never" data-test="cc-detail-side">
            <template #header><span>抄送详情（{{ can('api.10.047') ? 'API-10-047' : '行内摘要' }}）</span></template>
            <WfErrorAlert v-if="ccDetailError" :error="ccDetailError" @close="ccDetailError = null" @refresh="selectedCcId && openCcDetail({ id: selectedCcId })" />
            <el-empty v-if="!ccDetail" description="点击左侧抄送行查看抄送详情，或点击「关联进度」查看该审批实例时间线" :image-size="70" />
            <template v-else>
              <div class="mb8">
                <WfTag :label="ccReadStateOf(ccDetail) === 'read' ? '已读' : '未读'" :type="ccReadStateOf(ccDetail) === 'read' ? 'success' : 'warning'" />
              </div>
              <el-descriptions :column="1" border size="small">
                <el-descriptions-item v-for="(val, key) in ccDetail" :key="String(key)" :label="String(key)">
                  <span class="small wrap">{{ typeof val === 'object' ? JSON.stringify(val) : String(val ?? '—') }}</span>
                </el-descriptions-item>
              </el-descriptions>
              <div class="btn-group mt12">
                <el-button v-if="can('api.10.047')" size="small" :loading="ccDetailLoading" @click="openRecordDetail('cc', String(ccDetail.id))">弹窗查看 047 详情</el-button>
                <el-button size="small" type="primary" @click="inspectCcInstance(ccDetail)">查看该实例审批时间线</el-button>
              </div>
            </template>
          </el-card>
        </div>
      </el-tab-pane>

      <!-- Tab 2 追踪 -->
      <el-tab-pane label="动作时间线与异常时段（31 / 45 / 34 / 48）" name="track">
        <el-form inline class="mb12" @submit.prevent>
          <el-form-item label="实例 ID（instance_id）">
            <el-input v-model="trackInstanceId" placeholder="输入审批实例 UUID" style="width: 340px" clearable data-test="track-instance-input" />
          </el-form-item>
          <el-form-item label="动作 action（031 白名单精确筛选）">
            <el-select v-model="actionFilter" filterable allow-create clearable placeholder="全部动作" style="width: 210px">
              <el-option v-for="a in ['sm1006-1-a01', 'sm1006-1-a02', 'sm1006-1-a03', 'sm1006-1-a06', 'sm1006-1-a07', 'sm1006-1-a08', 'remind']" :key="a" :label="a" :value="a" />
            </el-select>
          </el-form-item>
          <el-form-item label="异常类型 kind（034 白名单筛选）">
            <el-select v-model="pauseKindFilter" clearable placeholder="全部异常类型" style="width: 170px">
              <el-option v-for="(l, k) in WF_PAUSE_KIND_LABELS" :key="k" :label="l" :value="k" />
            </el-select>
          </el-form-item>
          <el-button type="primary" :loading="trackLoading" @click="loadTrackData" data-test="btn-load-track">加载时间线与异常时段</el-button>
        </el-form>

        <div class="mb12 btn-group">
          <el-input v-model="clientActionKw" size="small" placeholder="本页客户端关键字过滤（仅过滤已加载的 opinion / actor_id / action，不传给服务端）" clearable style="max-width: 480px" />
          <el-radio-group v-model="timelineOrder" size="small" data-test="timeline-order">
            <el-radio-button value="asc">时间线正序（happened_at 升序）</el-radio-button>
            <el-radio-button value="desc">最新在上（倒序）</el-radio-button>
          </el-radio-group>
          <span class="small muted">仅对已加载页内排序，跨页以服务端游标顺序为准</span>
        </div>

        <WfErrorAlert v-if="trackError" :error="trackError" @close="trackError = null" @refresh="loadTrackData" @reset-filter="actionFilter = ''; pauseKindFilter = ''; loadTrackData()" />

        <el-row :gutter="14" v-loading="trackLoading">
          <el-col :span="14" :xs="24" :md="14">
            <h4 class="sub-title">审批动作时间线（API-10-031 · {{ filteredActions.length }} 条）</h4>
            <el-empty v-if="!filteredActions.length" description="输入实例 ID 点击加载后展示动作轨迹；或从抄送列表点击「关联进度」直达" :image-size="70" />
            <el-timeline v-else>
              <el-timeline-item v-for="row in filteredActions" :key="String(row.id)" :timestamp="formatDateTime(row.happened_at)" placement="top" :type="String(row.action).includes('a06') ? 'success' : String(row.action).includes('a07') || String(row.action).includes('reject') ? 'danger' : 'primary'">
                <el-card shadow="never" class="act-card">
                  <div class="card-head mb4">
                    <div>
                      <strong>{{ actionDisplayLabel(row.action) }}</strong>
                      <code class="small ml6">{{ row.action }}</code>
                    </div>
                    <el-button v-if="can('api.10.045')" size="small" text type="primary" @click="openRecordDetail('action', String(row.id))">详情 045</el-button>
                  </div>
                  <div class="small muted">操作者：<code>{{ shortUuid(row.actor_id) }}</code> <span v-if="row.task_id"> · 任务 <code>{{ shortUuid(row.task_id) }}</code></span> <span v-if="row.next_employee_id"> · 下一处理人 <code>{{ shortUuid(row.next_employee_id) }}</code></span></div>
                  <div class="opinion-box mt6">{{ row.opinion ? String(row.opinion) : '（无意见内容或已被服务端字段权限裁剪）' }}</div>
                  <div v-if="changedKeys(row.changed_fields).length" class="mt6">
                    <div class="small muted">变更字段：</div>
                    <el-tag v-for="k in changedKeys(row.changed_fields)" :key="k" size="small" effect="plain" class="mr4 mb4">{{ k }}</el-tag>
                    <pre class="json-pre">{{ JSON.stringify(row.changed_fields, null, 2) }}</pre>
                  </div>
                </el-card>
              </el-timeline-item>
            </el-timeline>
          </el-col>

          <el-col :span="10" :xs="24" :md="10">
            <h4 class="sub-title">异常时段（API-10-034 · wf-pause）</h4>
            <el-table :data="pauseRows" size="small" border empty-text="该实例无挂起/异常时段记录">
              <el-table-column label="类型 kind" width="120">
                <template #default="{ row }">{{ pauseKindLabel(row.kind) }}</template>
              </el-table-column>
              <el-table-column label="起止时间" min-width="175">
                <template #default="{ row }">
                  <div class="small">{{ formatDateTime(row.starts_at) }}</div>
                  <div class="small">
                    <el-tag v-if="!row.ends_at" size="small" type="warning">持续中</el-tag>
                    <span v-else>{{ formatDateTime(row.ends_at) }}</span>
                  </div>
                </template>
              </el-table-column>
              <el-table-column prop="reason" label="原因" min-width="110" show-overflow-tooltip />
              <el-table-column label="详情" width="95">
                <template #default="{ row }">
                  <el-button v-if="can('api.10.048')" size="small" text type="primary" @click="openRecordDetail('pause', String(row.id))">048</el-button>
                </template>
              </el-table-column>
            </el-table>
            <p class="muted small mt8">注：后端 034 筛选白名单为 instance_id / kind / cursor / limit（不支持 step_id 服务端过滤），故前端不向服务端传 step_id。</p>
          </el-col>
        </el-row>
      </el-tab-pane>

      <!-- Tab 3 按原单查审批（056） -->
      <el-tab-pane label="按原单查审批进度（56 补口）" name="byObject">
        <template v-if="can('api.10.056')">
          <el-form inline @submit.prevent class="mb12">
            <el-form-item label="原单资源 resource">
              <el-select v-model="objQuery.resource" filterable style="width: 280px">
                <el-option v-for="s in APPROVAL_RESOURCE_SPECS" :key="s.resource" :label="s.label" :value="s.resource" />
              </el-select>
            </el-form-item>
            <el-form-item label="原单 object_id">
              <el-input v-model="objQuery.object_id" placeholder="原单 UUID" style="width: 330px" clearable data-test="byobject-oid" />
            </el-form-item>
            <el-button type="primary" :loading="objLoading" @click="queryByObject(true)" data-test="btn-query-byobject">查询审批记录（056）</el-button>
          </el-form>
          <WfErrorAlert v-if="objError" :error="objError" @close="objError = null" @refresh="queryByObject(true)" @reset-cursor="queryByObject(true)" />
          <el-table :data="objRows" size="small" border v-loading="objLoading" empty-text="该原单下无审批记录（或您对原单无可见范围）">
            <el-table-column prop="number" label="审批单号" min-width="150" />
            <el-table-column label="实例 ID" min-width="120"><template #default="{ row }"><code>{{ shortUuid(row.id) }}</code></template></el-table-column>
            <el-table-column label="状态" width="115">
              <template #default="{ row }">
                <WfTag :label="metaOf(WF_INSTANCE_STATE_META, row.state).label" :type="metaOf(WF_INSTANCE_STATE_META, row.state).type" :code="String(row.state)" />
              </template>
            </el-table-column>
            <el-table-column prop="source_version" label="源单版本" width="86" />
            <el-table-column label="提交时间" min-width="155"><template #default="{ row }">{{ formatDateTime(row.submitted_at) }}</template></el-table-column>
            <el-table-column label="操作" width="150">
              <template #default="{ row }">
                <el-button size="small" text type="primary" @click="traceObjInstance(row)">查看该实例轨迹</el-button>
              </template>
            </el-table-column>
          </el-table>
          <div class="pager-bar mt8">
            <el-button size="small" :disabled="!cursorNavCanPrev(objNav) || objLoading" @click="objNav = cursorNavPrev(objNav); objCursor = objNav.current; queryByObject(false)">上一页</el-button>
            <el-button size="small" :disabled="!objHasMore || !objCursor || objLoading" @click="objNav = cursorNavNext(objNav, objCursor); objCursor = objNav.current; queryByObject(false)">下一页</el-button>
          </div>
        </template>
        <el-alert v-else type="info" :closable="false" title="当前账号未授按原单查审批权限（api.10.056）" description="请切换具备 wf_instance:list_by_object 权限的账号查询。" />
      </el-tab-pane>
    </el-tabs>

    <WfSmPanel :sm-ids="['SM1012-1']" :current-state="ccDetail ? ccReadStateOf(ccDetail) : undefined" />

    <el-drawer v-model="detailDrawerVisible" :title="detailDrawerTitle" size="48%">
      <WfErrorAlert v-if="detailDrawerError" :error="detailDrawerError" @close="detailDrawerError = null" />
      <div v-loading="detailDrawerLoading">
        <el-descriptions v-if="detailDrawerData" :column="1" border size="small">
          <el-descriptions-item v-for="(val, key) in detailDrawerData" :key="String(key)" :label="String(key)">
            <span class="small wrap">{{ typeof val === 'object' ? JSON.stringify(val) : String(val ?? '—') }}</span>
          </el-descriptions-item>
        </el-descriptions>
        <p v-if="detailDrawerData" class="muted small mt12">全部返回内容均为纯文本渲染（Vue 插值自动转义），不执行任何脚本或 HTML。</p>
      </div>
    </el-drawer>
  </div>
</template>

<style scoped>
.page { padding: 4px 2px 24px; }
.page-header { display: flex; justify-content: space-between; align-items: flex-start; gap: 12px; flex-wrap: wrap; margin-bottom: 14px; }
.page-header h2 { margin: 0 0 6px; display: flex; align-items: center; gap: 8px; }
.muted { color: var(--el-text-color-secondary); }
.small { font-size: 12px; }
.wrap { word-break: break-all; white-space: normal; }
.mb12 { margin-bottom: 12px; }
.mb8 { margin-bottom: 8px; }
.mb4 { margin-bottom: 4px; }
.mt12 { margin-top: 12px; }
.mt8 { margin-top: 8px; }
.mt6 { margin-top: 6px; }
.ml6 { margin-left: 6px; }
.mr4 { margin-right: 4px; }
.btn-group, .header-actions, .pager-bar { display: flex; flex-wrap: wrap; gap: 6px; align-items: center; }
.btn-group .el-button + .el-button { margin-left: 0; }
.card-head { display: flex; justify-content: space-between; align-items: center; flex-wrap: wrap; gap: 8px; }
.cc-toolbar { display: flex; flex-wrap: wrap; gap: 8px; align-items: center; }
.cc-grid { display: grid; grid-template-columns: minmax(520px, 1.35fr) minmax(360px, 1fr); gap: 12px; align-items: start; }
@media (max-width: 1280px) { .cc-grid { grid-template-columns: 1fr; } }
.act-card { padding: 6px; }
.opinion-box { background: var(--el-fill-color-light); padding: 6px 8px; border-radius: 4px; white-space: pre-wrap; word-break: break-word; font-size: 13px; }
.json-pre { font-size: 12px; max-height: 180px; overflow: auto; background: var(--el-fill-color-lighter); padding: 6px; border-radius: 4px; }
.sub-title { margin: 4px 0 8px; font-size: 13px; }
</style>
