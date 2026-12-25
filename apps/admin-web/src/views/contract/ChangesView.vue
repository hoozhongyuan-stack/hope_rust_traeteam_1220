<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { useRoute } from 'vue-router'
import { ElMessage } from 'element-plus'
import PageHeader from '@/components/PageHeader.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import B3ActionDialog, { type B3ActionPayload } from '@/components/b3/B3ActionDialog.vue'
import VersionConflictCard from '@/components/b2/VersionConflictCard.vue'
import { useSessionStore } from '@/stores/session'
import { useB3Context } from '@/composables/b3Context'
import { ctApi } from '@/lib/apiB3'
import { asRows, str, type Row } from '@/lib/b2Types'
import {
  B4_NOT_CONNECTED,
  DEFERRED_FEATURES,
  b3Tone,
  buildActionBody,
  buildChangeBody,
  changeActions,
  changeCompareRows,
  changeLabel,
  describeB3Error,
  errText,
  moneyOrMasked,
  textOrMasked,
  versionLabel,
  type B3ActionOption,
} from '@/lib/b3Logic'

const session = useSessionStore()
const ctx = useB3Context()
const route = useRoute()

const filters = reactive({ oldId: '', newId: '', status: '' })
const items = ref<Row[]>([])
const hasMore = ref(false)
const nextCursor = ref<string | null>(null)
const loading = ref(false)
const loadedOnce = ref(false)
const listError = ref<unknown>(null)
const denied = ref(false)

const routeContractId = ref('')
const activeVersion = ref<Row | null>(null)
const activeLines = ref<Row[]>([])

const selectedId = ref('')
const detail = ref<Row | null>(null)
const oldVersion = ref<Row | null>(null)
const newVersion = ref<Row | null>(null)
const detailError = ref('')
const detailForbidden = ref('')
const detailLoading = ref(false)

const createVisible = ref(false)
const createError = ref('')
const saving = ref(false)
const form = reactive({
  versionId: '',
  kind: '减免',
  delta: '',
  lineIdsText: '',
  receivableIdsText: '',
  projectIdsText: '',
  rightIdsText: '',
  reason: '',
})

const actionDialog = reactive({ visible: false, option: null as B3ActionOption | null })

const canCreate = () => ctx.canDo('ct.change.create')
const canReadDetail = () => session.can('API-03-054')
const actions = computed<B3ActionOption[]>(() => (detail.value ? changeActions(detail.value) : []))
const compareRows = computed(() => changeCompareRows(oldVersion.value, newVersion.value))

function queryOf(cursor?: string | null): Record<string, string | number> {
  const q: Record<string, string | number> = { limit: 20 }
  if (filters.oldId.trim()) q.old_id = filters.oldId.trim()
  if (filters.newId.trim()) q.new_id = filters.newId.trim()
  if (filters.status) q.status = filters.status
  if (cursor) q.cursor = cursor
  return q
}

async function load(reset = true) {
  if (!session.can('API-03-042')) {
    denied.value = true
    items.value = []
    return
  }
  denied.value = false
  loading.value = true
  listError.value = null
  try {
    const res = await ctApi.listChanges(queryOf(reset ? null : nextCursor.value))
    const enriched = await Promise.all(res.items.map((c) => ctApi.getChange(str(c, 'id')).catch(() => c)))
    items.value = reset ? enriched : [...items.value, ...enriched]
    hasMore.value = res.hasMore
    nextCursor.value = res.nextCursor
    loadedOnce.value = true
  } catch (err) {
    listError.value = err
    if (reset) items.value = []
  } finally {
    loading.value = false
  }
}

async function loadMore() {
  if (!hasMore.value || loading.value) return
  await load(false)
}

function resetFilters() {
  filters.oldId = ''
  filters.newId = ''
  filters.status = ''
  void load(true)
}

async function loadContractContext(contractId: string) {
  routeContractId.value = contractId
  try {
    const vRes = await ctApi.listVersions({ contract_id: contractId, limit: 50 })
    const act = vRes.items.find((v) => str(v, 'state') === 'active') || null
    if (act) {
      activeVersion.value = await ctApi.getVersion(str(act, 'id'))
      const lRes = await ctApi.listLines({ version_id: str(act, 'id'), limit: 100 })
      activeLines.value = lRes.items
    }
  } catch {
    activeVersion.value = null
    activeLines.value = []
  }
}

async function openDetail(id: string) {
  detailError.value = ''
  detailForbidden.value = ''
  if (!canReadDetail()) {
    detailForbidden.value = '当前账号缺少 API-03-054（变更单详情读取），不发起详情请求。'
    detail.value = null
    return
  }
  selectedId.value = id
  detailLoading.value = true
  try {
    const c = await ctApi.getChange(id)
    detail.value = c
    oldVersion.value = c.old_id ? await ctApi.getVersion(str(c, 'old_id')).catch(() => null) : null
    newVersion.value = c.new_id ? await ctApi.getVersion(str(c, 'new_id')).catch(() => null) : null
  } catch (err) {
    detail.value = null
    detailError.value = describeB3Error(err as { status?: number; code?: string; message?: string })
  } finally {
    detailLoading.value = false
  }
}

async function refreshDetail() {
  if (selectedId.value) await openDetail(selectedId.value)
}

function openCreate() {
  if (!canCreate()) {
    ElMessage.warning('当前账号缺少 API-03-006（提交补充协议）权限点。')
    return
  }
  createError.value = ''
  form.versionId = activeVersion.value ? str(activeVersion.value, 'id') : ''
  form.kind = '减免'
  form.delta = ''
  form.lineIdsText = activeLines.value.map((l) => str(l, 'id')).join(',')
  form.receivableIdsText = ''
  form.projectIdsText = ''
  form.rightIdsText = ''
  form.reason = ''
  createVisible.value = true
}

async function fillLinesFromVersion() {
  const vid = form.versionId.trim()
  if (!vid) return
  try {
    const v = await ctApi.getVersion(vid)
    activeVersion.value = v
    const lRes = await ctApi.listLines({ version_id: vid, limit: 100 })
    activeLines.value = lRes.items
    form.lineIdsText = activeLines.value.map((l) => str(l, 'id')).join(',')
  } catch {
    // 服务端会在提交时返回 404/409
  }
}

async function submitCreate() {
  createError.value = ''
  const vid = form.versionId.trim()
  if (!vid) {
    createError.value = '请填写当前有效版本 version_id'
    return
  }
  const built = buildChangeBody({
    kind: form.kind,
    delta: form.delta,
    lineIdsText: form.lineIdsText,
    receivableIdsText: form.receivableIdsText,
    projectIdsText: form.projectIdsText,
    rightIdsText: form.rightIdsText,
    reason: form.reason,
  })
  if (!built.ok) {
    createError.value = built.error || '表单校验未通过'
    return
  }
  saving.value = true
  try {
    const v = activeVersion.value && str(activeVersion.value, 'id') === vid ? activeVersion.value : await ctApi.getVersion(vid)
    if (str(v, 'state') !== 'active') {
      createError.value = `仅当前有效版本可提交补充协议（当前：${versionLabel(v.state)}）；否则服务端返回 409 03_006_BASE。`
      return
    }
    const res = await ctx.runWrite<Row>({
      ruleId: 'ct.change.create',
      resource: 'ct-version',
      id: vid,
      row: v,
      localBody: { state: v.state, revision: v.revision },
      send: (version) => ctApi.createChange(vid, built.body, version),
      successText: '补充协议已提交（草稿）；送审后按差额生效，禁止整单重复累计',
      throwOnError: true,
    })
    createVisible.value = false
    await load(true)
    const newId = res ? str(res, 'change_id') : ''
    if (newId) await openDetail(newId)
  } catch (err) {
    createError.value = describeB3Error(err as { status?: number; code?: string; message?: string })
  } finally {
    saving.value = false
  }
}

function openAction(option: B3ActionOption) {
  if (!detail.value) return
  if (!ctx.canDo(option.ruleId)) {
    ElMessage.warning(ctx.decisionOf(option.ruleId).reason)
    return
  }
  actionDialog.option = option
  actionDialog.visible = true
}

async function submitAction(payload: B3ActionPayload) {
  const option = actionDialog.option
  const c = detail.value
  if (!option || !c) return
  const built = buildActionBody({
    reason: payload.reason,
    evidenceText: payload.evidence_ids.join(','),
    approvalId: payload.approval_id || '',
    until: payload.until || '',
    conclusion: payload.conclusion || '',
  })
  if (!built.ok) throw new Error(built.error || '表单校验未通过')
  const id = str(c, 'id')
  const done = await ctx.runWrite({
    ruleId: option.ruleId,
    resource: 'ct-change',
    id,
    row: c,
    localBody: { status: c.status, change_no: c.change_no },
    labels: { status: '变更单状态 status', change_no: '变更单号 change_no' },
    send: (version) => ctApi.transition('ct-change', id, option.act, built.body, version),
    successText: `${option.label}成功（SM0308-1 ${option.act}）`,
    throwOnError: true,
    onSuccess: async () => {
      await refreshDetail()
      await load(true)
    },
  })
  if (done === undefined) throw new Error('__B3_VERSION_HANDLED__')
}

function contractIdOfDetail(): string {
  return oldVersion.value ? str(oldVersion.value, 'contract_id') : ''
}

onMounted(async () => {
  if (typeof route.query.contract_id === 'string') {
    await loadContractContext(route.query.contract_id)
  }
  await load(true)
  if (typeof route.query.change_id === 'string') await openDetail(route.query.change_id)
})
</script>

<template>
  <div class="b3-page">
    <PageHeader
      title="补充协议与合同变更"
      ui-code="UI-03-05"
      description="原版与变更版对照、差额及影响清单；提交补充协议与 SM0308-1 送审/生效/撤回"
      extra-meta="REQ-03-1.4 / API-03-006/029～031/042/054"
    >
      <template #actions>
        <el-button type="primary" data-test="ch-create" :disabled="!canCreate()" @click="openCreate">提交补充协议</el-button>
      </template>
    </PageHeader>

    <el-alert v-if="denied" type="error" :closable="false" show-icon data-test="ch-denied" title="当前账号无合同变更访问权限（API-03-042），未发起任何业务请求。" />

    <el-card shadow="never" style="margin-bottom: 12px">
      <div class="b3-filters">
        <el-input v-model="filters.oldId" placeholder="原版 old_id（版本）" class="mono" data-test="ch-filter-old" style="width: 250px" />
        <el-input v-model="filters.newId" placeholder="新版 new_id（版本）" class="mono" data-test="ch-filter-new" style="width: 250px" />
        <el-select v-model="filters.status" placeholder="变更状态" clearable data-test="ch-filter-status" style="width: 140px">
          <el-option v-for="s in ['draft', 'review', 'signing', 'active', 'withdrawn']" :key="s" :label="changeLabel(s)" :value="s" />
        </el-select>
        <el-button type="primary" data-test="ch-search" @click="load(true)">查询</el-button>
        <el-button data-test="ch-reset" @click="resetFilters">重置筛选</el-button>
      </div>
      <p v-if="activeVersion" class="muted" style="font-size: 12px; margin: 8px 0 0" data-test="ch-active-version">
        当前关联合同有效版本：第 {{ activeVersion.revision }} 版（{{ versionLabel(activeVersion.state) }}，{{ activeVersion.id }}）——可提交补充协议。
      </p>
    </el-card>

    <VersionConflictCard :info="ctx.conflict.value" @close="ctx.conflict.value = null" />

    <el-alert v-if="listError" type="error" :closable="false" show-icon :title="errText(listError)" style="margin-bottom: 12px" data-test="ch-list-error" />

    <el-card shadow="never" style="margin-bottom: 12px">
      <el-table v-loading="loading" :data="items" size="small" border data-test="ch-table">
        <el-table-column label="变更单号" min-width="180"><template #default="{ row }"><span class="mono" data-test="ch-row-no">{{ row.change_no }}</span></template></el-table-column>
        <el-table-column prop="kind" label="变更类型" width="100" />
        <el-table-column label="状态" width="100">
          <template #default="{ row }"><el-tag size="small" :type="b3Tone(row.status)" :data-test="`ch-row-status-${row.change_no}`">{{ changeLabel(row.status) }}</el-tag></template>
        </el-table-column>
        <el-table-column label="固定含税差额 delta" min-width="150">
          <template #default="{ row }"><span class="mono" data-test="ch-row-delta">{{ moneyOrMasked(row.delta) }}</span></template>
        </el-table-column>
        <el-table-column label="原版→新版" min-width="180">
          <template #default="{ row }"><span class="mono" style="font-size: 11px">{{ String(row.old_id || '').slice(0, 8) }}… → {{ row.new_id ? String(row.new_id).slice(0, 8) + '…' : '待生成' }}</span></template>
        </el-table-column>
        <el-table-column label="生效时间" min-width="160"><template #default="{ row }">{{ row.effective_at || '—' }}</template></el-table-column>
        <el-table-column label="操作" width="110" fixed="right">
          <template #default="{ row }">
            <el-button v-if="canReadDetail()" size="small" type="primary" link :data-test="`ch-open-${row.id}`" @click="openDetail(row.id)">查看对照</el-button>
          </template>
        </el-table-column>
      </el-table>
      <EmptyBlock
        v-if="loadedOnce && !items.length && !loading"
        :filter-empty="Boolean(filters.oldId || filters.newId || filters.status)"
        description="暂无合同变更"
        :can-create="canCreate()"
        create-label="提交补充协议"
        @clear="resetFilters"
        @create="openCreate"
      />
      <div v-if="hasMore" style="margin-top: 10px; text-align: center">
        <el-button :loading="loading" data-test="ch-load-more" @click="loadMore">加载更多</el-button>
      </div>
    </el-card>

    <el-alert v-if="detailForbidden" type="warning" :closable="false" show-icon :title="detailForbidden" data-test="ch-detail-forbidden" style="margin-bottom: 12px" />

    <el-card v-if="detail || detailError" v-loading="detailLoading" shadow="never" data-test="ch-detail-card">
      <template #header>
        <div class="actions-row" style="justify-content: space-between">
          <strong>变更单详情与原版/变更版对照（API-03-054）</strong>
          <el-button size="small" text @click="detail = null">关闭详情</el-button>
        </div>
      </template>
      <el-alert v-if="detailError" type="error" :closable="false" show-icon :title="detailError" data-test="ch-detail-error" />
      <template v-else-if="detail">
        <div class="b3-status-band">
          <div class="b3-status-cell">
            <span class="muted" style="font-size: 12px">变更状态 status</span>
            <el-tag :type="b3Tone(detail.status)" data-test="ch-detail-status">{{ changeLabel(detail.status) }}</el-tag>
          </div>
          <el-tag type="info">变更单号 {{ detail.change_no }}</el-tag>
          <el-tag type="info">类型 {{ detail.kind }}</el-tag>
          <el-tag type="info" data-test="ch-detail-delta">差额 delta：{{ moneyOrMasked(detail.delta) }}</el-tag>
          <el-tag type="info">row_version v{{ detail.row_version }}</el-tag>
        </div>

        <div class="actions-row" style="margin-bottom: 12px" data-test="ch-actions">
          <div v-for="opt in actions" :key="opt.act" class="b3-action-item">
            <el-button
              v-if="ctx.canDo(opt.ruleId)"
              size="small"
              :type="opt.danger ? 'danger' : 'primary'"
              plain
              :disabled="Boolean(opt.disabledReason)"
              :data-test="`ch-action-${opt.act}`"
              @click="openAction(opt)"
            >
              {{ opt.label }}
            </el-button>
            <span v-if="opt.needsApproval === 'optional'" class="b3-inline-reason" :data-test="`ch-suspend-hint-${opt.act}`">
              未携带已通过审批单时进入评审（review）挂起，待审批中心（B5）处理；不伪造通过。
            </span>
            <span v-else-if="opt.needsApproval === 'required'" class="b3-inline-reason" :data-test="`ch-approval-hint-${opt.act}`">
              需已通过审批单（审批中心 B5）；无审批凭据暂不能办理，不伪造通过。
            </span>
            <span v-if="opt.disabledReason" class="b3-inline-reason">{{ opt.disabledReason }}</span>
          </div>
          <span v-if="!actions.length" class="muted">当前变更状态无可用人工动作；审批人通过/驳回与系统联动无模块 03 路由（TBD-43/51）。</span>
        </div>

        <el-alert
          v-if="detail.status === 'review'"
          type="warning"
          :closable="false"
          show-icon
          style="margin-bottom: 12px"
          data-test="ch-review-pending"
          title="变更单评审中（挂起）：审批决定由审批中心（B5）处理，本页无通过/驳回路由（TBD-43）；不会伪造审批通过。"
        />

        <el-descriptions :column="2" size="small" border style="margin-bottom: 10px">
          <el-descriptions-item label="原版 old_id"><span class="mono">{{ detail.old_id }}</span></el-descriptions-item>
          <el-descriptions-item label="新版 new_id"><span class="mono">{{ detail.new_id || '尚未生成（审批通过并生效后生成）' }}</span></el-descriptions-item>
          <el-descriptions-item label="补充协议版本 supplement_id"><span class="mono">{{ detail.supplement_id || '—' }}</span></el-descriptions-item>
          <el-descriptions-item label="审批单 approval_id"><span class="mono">{{ detail.approval_id || '—（未消费审批凭据）' }}</span></el-descriptions-item>
          <el-descriptions-item label="生效时间 effective_at">{{ textOrMasked(detail.effective_at) }}</el-descriptions-item>
          <el-descriptions-item label="变更原因 reason" :span="2">{{ detail.reason }}</el-descriptions-item>
          <el-descriptions-item label="影响范围 impact" :span="2"><span class="mono">{{ textOrMasked(detail.impact) }}</span></el-descriptions-item>
        </el-descriptions>

        <h3 class="b3-h3">原版与变更版对照（固定含税差额按差额生效，不重复累计整单）</h3>
        <el-table :data="compareRows" size="small" border data-test="ch-compare">
          <el-table-column prop="label" label="字段" min-width="180" />
          <el-table-column prop="oldValue" label="原版" min-width="200" />
          <el-table-column prop="newValue" label="变更版" min-width="200" />
          <el-table-column label="差异" width="90">
            <template #default="{ row }">
              <el-tag size="small" :type="row.differs ? 'warning' : 'info'">{{ row.differs ? '有差异' : '一致' }}</el-tag>
            </template>
          </el-table-column>
        </el-table>
        <p v-if="!newVersion" class="muted" style="font-size: 12px" data-test="ch-no-diff">
          {{ detail.status === 'active' ? '暂无新版版本数据' : '变更尚未生效，暂无新版版本（无差异）。' }}
        </p>

        <h3 class="b3-h3">影响清单（应收/项目/权益/发票/提成）</h3>
        <el-descriptions :column="2" size="small" border>
          <el-descriptions-item label="应收/财务调整"><span data-test="ch-impact-finance">{{ B4_NOT_CONNECTED }}</span></el-descriptions-item>
          <el-descriptions-item label="发票调整"><span data-test="ch-impact-invoice">{{ B4_NOT_CONNECTED }}</span></el-descriptions-item>
          <el-descriptions-item label="项目/工单影响"><span data-test="ch-impact-project">—（项目 S2 未接入）</span></el-descriptions-item>
          <el-descriptions-item label="提成影响"><span data-test="ch-impact-commission">{{ B4_NOT_CONNECTED }}</span></el-descriptions-item>
        </el-descriptions>
        <p class="muted" style="font-size: 12px">
          减款优先未触发计划、超额转待处理、发票调整与退款属 B4 财务（TBD-50/TBD-52）；本页不展示任何财务调减/退款/开票结论，生效只确认差额并把跨批调整写为幂等事实通知财务。
        </p>

        <div class="actions-row" style="margin-top: 8px">
          <el-button v-if="contractIdOfDetail()" size="small" plain data-test="ch-goto-versions" @click="$router.push({ path: '/contract/versions', query: { contract_id: contractIdOfDetail() } })">查看合同版本</el-button>
          <el-button size="small" disabled data-test="ch-deferred-pdf">导出 / 打印（未开放，B6）</el-button>
        </div>
      </template>
    </el-card>

    <el-card shadow="never" style="margin-top: 12px">
      <template #header><strong>顺延与禁用能力说明（不冒充已实现）</strong></template>
      <div class="b3-deferred-list">
        <div v-for="f in DEFERRED_FEATURES" :key="f.key" class="b3-deferred-item">
          <el-button size="small" disabled :data-test="`ch-deferred-${f.key}`">{{ f.label }}（未开放）</el-button>
          <span class="muted">{{ f.reason }}</span>
        </div>
      </div>
    </el-card>

    <el-dialog v-model="createVisible" title="提交补充协议（API-03-006）" width="700px" style="max-width: calc(100vw - 32px); max-height: 88vh">
      <el-alert v-if="createError" type="error" :closable="false" show-icon :title="createError" style="margin-bottom: 12px" data-test="ch-form-error" />
      <el-form label-position="top">
        <div class="b3-grid-2">
          <el-form-item label="当前有效版本 version_id（仅 active 可提交）" required>
            <el-input v-model="form.versionId" class="mono" data-test="ch-form-version" @blur="fillLinesFromVersion" />
          </el-form-item>
          <el-form-item label="变更类型 kind" required>
            <el-select v-model="form.kind" data-test="ch-form-kind">
              <el-option label="增补" value="增补" />
              <el-option label="减免" value="减免" />
              <el-option label="延期" value="延期" />
              <el-option label="终止（请走 SM0302-2-A04 终止动作）" value="终止" disabled />
            </el-select>
          </el-form-item>
          <el-form-item label="固定含税差额 delta（可为负，如 -8000.00）" required>
            <el-input v-model="form.delta" class="mono" data-test="ch-form-delta" placeholder="-8000.00" />
          </el-form-item>
          <el-form-item label="受影响标的行 line_ids（逗号分隔，须属当前有效版本）">
            <el-input v-model="form.lineIdsText" class="mono" data-test="ch-form-lines" />
          </el-form-item>
          <el-form-item label="应收行 receivable_ids（可选，B4）">
            <el-input v-model="form.receivableIdsText" class="mono" data-test="ch-form-receivables" />
          </el-form-item>
          <el-form-item label="项目 project_ids（可选，S2）">
            <el-input v-model="form.projectIdsText" class="mono" data-test="ch-form-projects" />
          </el-form-item>
          <el-form-item label="权益 right_ids（可选，B4）">
            <el-input v-model="form.rightIdsText" class="mono" data-test="ch-form-rights" />
          </el-form-item>
        </div>
        <el-form-item label="变更依据 reason（1~1000 字）" required>
          <el-input v-model="form.reason" type="textarea" :rows="3" :maxlength="1000" show-word-limit data-test="ch-form-reason" />
        </el-form-item>
        <p v-if="activeLines.length" class="muted" style="font-size: 12px">
          当前有效版本标的行：<span v-for="l in activeLines" :key="String(l.id)" class="mono">{{ l.line_no }}. {{ l.title }}（{{ String(l.id).slice(0, 8) }}…） </span>
        </p>
        <p class="muted" style="font-size: 12px">
          原版冻结保留，变更生效生成/切换新履约版本且原版转 replaced（唯一 active 版本）；差额及影响齐备，送审可携带已通过审批单消费并连续完成通过（signing），否则进入评审挂起（B5）。逐项原值/新值/生效时间与工单/发票/提成明细未定义（TBD-50），按现有字段展示。
        </p>
      </el-form>
      <template #footer>
        <el-button :disabled="saving" @click="createVisible = false">取消</el-button>
        <el-button type="primary" :loading="saving" data-test="ch-submit" @click="submitCreate">提交补充协议</el-button>
      </template>
    </el-dialog>

    <B3ActionDialog
      v-if="actionDialog.option"
      v-model="actionDialog.visible"
      :title="`${actionDialog.option.label}（合同变更单）`"
      :action-label="actionDialog.option.label"
      :target-summary="detail ? `变更单 ${detail.change_no} · ${changeLabel(detail.status)} · 差额 ${moneyOrMasked(detail.delta)}` : ''"
      :impact-text="actionDialog.option.danger ? '危险动作：变更单状态将变更并写审计；撤回释放预留。' : '将按当前状态执行精确动作码；生效只确认差额，禁止整单重复累计。'"
      :danger="actionDialog.option.danger"
      :reason-default="actionDialog.option.reasonDefault"
      :needs-evidence="Boolean(actionDialog.option.needsEvidence)"
      :evidence-hint="actionDialog.option.evidenceHint || ''"
      :needs-approval="actionDialog.option.needsApproval || 'none'"
      :approval-hint="actionDialog.option.approvalHint || ''"
      :submit="submitAction"
    />
  </div>
</template>
