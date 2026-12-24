<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { ElMessage } from 'element-plus'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import ErrorBanner from '@/components/ErrorBanner.vue'
import ActionButton from '@/components/b2/ActionButton.vue'
import VersionConflictCard from '@/components/b2/VersionConflictCard.vue'
import ContractGapAlert from '@/components/b2/ContractGapAlert.vue'
import RecordField from '@/components/b2/RecordField.vue'
import { listRecords, crmB2Api } from '@/lib/apiB2'
import { provideB2Context } from '@/composables/b2Context'
import { sumVisibleDecimals } from '@/lib/b2Logic'
import { isDecimalText } from '@/lib/decimal'
import { isMaskedValue } from '@/lib/mask'
import { OPP_KIND_OPTIONS, LOSS_REASONS } from '@/lib/b2Catalog'
import { enumLabel, str, type Row } from '@/lib/b2Types'
import { ratioToPercentText, formatMoney } from '@/lib/decimal'
import { formatDateTime } from '@/lib/time'

const route = useRoute()
const router = useRouter()
const ctx = provideB2Context()

const opportunities = ref<Row[]>([])
const stages = ref<Row[]>([])
const pipelines = ref<Row[]>([])
const customers = ref<Row[]>([])
const stageEvents = ref<Row[]>([])
const oppProducts = ref<Row[]>([])
const loading = ref(true)
const error = ref<unknown>(null)

const pipelineFilter = ref('')
const keyword = ref('')
const stateFilter = ref('')

// 新建商机
const createOpen = ref(false)
const createError = ref('')
const createSaving = ref(false)
const createForm = reactive({
  customer_id: typeof route.query.customer === 'string' ? route.query.customer : '',
  name: '',
  kind: 'new_purchase',
  source: '销售开拓',
  stage_id: '',
  expected: '80000.00',
})

// 阶段推进预览抽屉（拖拽不落库）
const stageOpen = ref(false)
const stageOpp = ref<Row | null>(null)
const stageTargetId = ref('')
const stageReason = ref('')
const stageEvidenceText = ref('')
const stageError = ref('')
const stageSaving = ref(false)

// 商机名称修改
const renameOpen = ref(false)
const renameTarget = ref<Row | null>(null)
const renameValue = ref('')

// 暂停 / 输单动作
const actOpen = ref(false)
const actTarget = ref<{ row: Row; act: string; ruleId: string; label: string; kind: 'pause' | 'lose' } | null>(null)
const actReason = ref('')
const actResumeDate = ref('')
const actLossReason = ref(LOSS_REASONS[0])

// 详情
const detailOpen = ref(false)
const detailOpp = ref<Row | null>(null)

const visibleStages = computed(() =>
  stages.value
    .filter((s) => !pipelineFilter.value || str(s, 'pipeline_id') === pipelineFilter.value)
    .sort((a, b) => Number(a.sort || 0) - Number(b.sort || 0)),
)

const openStages = computed(() => visibleStages.value.filter((s) => str(s, 'outcome') === 'open'))
const wonStages = computed(() => visibleStages.value.filter((s) => str(s, 'outcome') === 'won'))
const lostStages = computed(() => visibleStages.value.filter((s) => str(s, 'outcome') === 'lost'))

// 兜底保护：阶段字典未返回时，用当前可见商机 stage_id 合成泳道列防止卡片被隐藏
const boardStages = computed(() => {
  if (openStages.value.length) return openStages.value
  const ids: string[] = []
  for (const o of filteredOpps.value) {
    const sid = str(o, 'stage_id')
    if (sid && !ids.includes(sid)) ids.push(sid)
  }
  return ids.map((id) => ({ id, name: `阶段 ${id.slice(0, 6)}…`, outcome: 'open', probability: '' }))
})

const filteredOpps = computed(() => {
  const kw = keyword.value.trim().toLowerCase()
  return opportunities.value.filter((o) => {
    if (stateFilter.value && str(o, 'state') !== stateFilter.value) return false
    if (pipelineFilter.value) {
      const s = stages.value.find((x) => str(x, 'id') === str(o, 'stage_id'))
      if (str(s, 'pipeline_id') !== pipelineFilter.value) return false
    }
    if (kw && !`${str(o, 'name')} ${str(o, 'code')}${str(o, 'customer_id')}`.toLowerCase().includes(kw)) return false
    return true
  })
})

function columnCards(stageId: string) {
  return filteredOpps.value.filter((o) => str(o, 'stage_id') === stageId)
}

function nextOpenStageId(stageId: string): string {
  // 严格在同一流程（pipeline_id）内按 sort 升序取下一非 won 阶段，避免多流程阶段字典混排时跨流程选阶段
  const cur = stages.value.find((s) => str(s, 'id') === stageId)
  const pool: Row[] = cur ? stages.value.filter((s) => str(s, 'pipeline_id') === str(cur, 'pipeline_id')) : boardStages.value
  const cols = [...pool].sort((a, b) => Number(a.sort || 0) - Number(b.sort || 0))
  const idx = cols.findIndex((s) => str(s, 'id') === stageId)
  if (idx < 0) return ''
  for (let i = idx + 1; i < cols.length; i += 1) {
    if (str(cols[i], 'outcome') !== 'won') return str(cols[i], 'id')
  }
  return ''
}

function customerName(id: unknown): string {
  const c = customers.value.find((x) => str(x, 'id') === String(id || ''))
  return c ? str(c, 'name') : `客户 ${str({ id }, 'id').slice(0, 8)}…`
}

const stageTargetStage = computed(() => {
  const found = stages.value.find((s) => str(s, 'id') === stageTargetId.value)
  if (found) return found
  if (!stageTargetId.value) return null
  return { id: stageTargetId.value, name: `目标阶段 ${stageTargetId.value.slice(0, 8)}…`, probability: '', skip_allowed: true, outcome: 'open', required_data: {} }
})

async function loadAll() {
  loading.value = true
  error.value = null
  try {
    await Promise.all([
      ctx.guardedLoad('crm-opportunity', () => listRecords('crm-opportunity'), (r) => (opportunities.value = r), (e) => (error.value = e)),
      ctx.guardedLoad('crm-stage', () => listRecords('crm-stage'), (r) => (stages.value = r)),
      ctx.guardedLoad('crm-pipeline', () => listRecords('crm-pipeline'), (r) => (pipelines.value = r)),
      ctx.guardedLoad('crm-customer', () => listRecords('crm-customer'), (r) => (customers.value = r)),
      ctx.guardedLoad('crm-stage-event', () => listRecords('crm-stage-event'), (r) => (stageEvents.value = r)),
      ctx.guardedLoad('crm-opp-product', () => listRecords('crm-opp-product'), (r) => (oppProducts.value = r)),
    ])
  } finally {
    loading.value = false
  }
}

onMounted(() => {
  void loadAll().then(() => {
    if (route.query.create === '1' && ctx.canDo('opp.create')) openCreate()
  })
})

function openCreate() {
  Object.assign(createForm, {
    customer_id: typeof route.query.customer === 'string' && route.query.customer ? String(route.query.customer) : createForm.customer_id || str(customers.value[0] || {}, 'id'),
    name: '',
    kind: 'new_purchase',
    source: '销售开拓',
    stage_id: openStages.value[0] ? str(openStages.value[0], 'id') : '',
    expected: '80000.00',
  })
  createError.value = ''
  createOpen.value = true
}

async function submitCreate() {
  createError.value = ''
  if (!createForm.customer_id) {
    createError.value = '必须选择客户 customer_id（须为当前可见客户）'
    return
  }
  if (!createForm.name.trim()) {
    createError.value = '商机名称必填'
    return
  }
  if (!createForm.stage_id) {
    createError.value = '缺少启用的初始阶段（outcome=open）；请先在流程配置中准备启用阶段'
    return
  }
  if (!isDecimalText(createForm.expected, 6) || Number(createForm.expected) < 0) {
    createError.value = '预计金额 expected 须为非负十进制数字符串（禁浮点运算）'
    return
  }
  createSaving.value = true
  try {
    await ctx.runAction('opp.create', () =>
      crmB2Api.createOpportunity({
        customer_id: createForm.customer_id,
        name: createForm.name.trim(),
        kind: createForm.kind,
        source: createForm.source.trim() || '销售开拓',
        stage_id: createForm.stage_id,
        expected: createForm.expected.trim(),
      }), {
        throwOnError: true,
        onSuccess: async () => {
          createOpen.value = false
          ElMessage.success('商机已创建（负责人由服务端按规则写入，日常商机转移接口未开放见 TBD-30）')
          await loadAll()
        },
      },
    )
  } catch (err) {
    createError.value = err instanceof Error ? err.message : String(err)
  } finally {
    createSaving.value = false
  }
}

/** 拖拽只本地预览不落库：打开确认抽屉补齐资料后再调 API-02-016。 */
function openStagePreview(opp: Row, targetStageId: string) {
  if (str(opp, 'state') !== 'open') {
    ElMessage.warning('只有 state=open 进行中的商机可推进销售阶段（暂停/赢单/输单商机不可推进阶段）')
    return
  }
  if (!targetStageId) {
    // 允许打开抽屉手工输入目标 stage_id
    stageOpp.value = opp
    stageTargetId.value = ''
    stageReason.value = ''
    stageEvidenceText.value = ''
    stageError.value = ''
    stageOpen.value = true
    return
  }
  const target = stages.value.find((s) => str(s, 'id') === targetStageId) || (targetStageId ? { id: targetStageId, outcome: 'open' } : null)
  if (!target) return
  if (str(target, 'outcome') === 'won') {
    ElMessage.warning('禁止手工确认成交（API-02-016 返回 02_016_WON）：won 仅由首份正式销售合同生效系统触发')
    return
  }
  if (targetStageId === str(opp, 'stage_id')) {
    ElMessage.info('目标阶段与当前阶段相同')
    return
  }
  stageOpp.value = opp
  stageTargetId.value = targetStageId
  stageReason.value = ''
  stageEvidenceText.value = ''
  stageError.value = ''
  stageOpen.value = true
}

function onDragStart(ev: DragEvent, opp: Row) {
  ev.dataTransfer?.setData('text/plain', str(opp, 'id'))
  if (ev.dataTransfer) ev.dataTransfer.effectAllowed = 'move'
}

function onDropStage(ev: DragEvent, stage: Row) {
  ev.preventDefault()
  const oid = ev.dataTransfer?.getData('text/plain') || ''
  const opp = opportunities.value.find((o) => str(o, 'id') === oid)
  if (opp) openStagePreview(opp, str(stage, 'id'))
}

async function submitStageAdvance() {
  const opp = stageOpp.value
  const targetId = stageTargetId.value.trim()
  if (!opp || !targetId) {
    stageError.value = '请填写有效的目标 stage_id UUID'
    return
  }
  stageError.value = ''
  const curStage = stages.value.find((s) => str(s, 'id') === str(opp, 'stage_id'))
  const targetSort = stageTargetStage.value && 'sort' in stageTargetStage.value ? Number(stageTargetStage.value.sort) : NaN
  const skipJump = curStage && Number.isFinite(targetSort) ? Math.abs(targetSort - Number(curStage.sort)) > 1 : false
  const toLost = str(stageTargetStage.value || {}, 'outcome') === 'lost'
  if ((skipJump || toLost) && !stageReason.value.trim()) {
    stageError.value = skipJump ? '跨阶段跳跃必须填写跳阶理由 reason（≤500 字）' : '推进到输单结局必须填写输单原因 reason'
    return
  }
  stageSaving.value = true
  try {
    const evidenceIds = stageEvidenceText.value
      .split(/[,，\s]+/)
      .map((x) => x.trim())
      .filter(Boolean)
    await ctx.runTransition('opp.stage', {
  resource: 'crm-opportunity',
  id: str(opp, 'id'),
  row: opp,
  send: (v: number) => crmB2Api.advanceStage(str(opp, 'id'), { stage_id: targetId, evidence_ids: evidenceIds, ...(stageReason.value.trim() ? { reason: stageReason.value.trim() } : {}) }, v),
  onSuccess: async () => {
          stageOpen.value = false
          ElMessage.success('阶段推进成功，已写入 crm_stage_event 阶段轨迹')
          await loadAll()
        },
  throwOnError: true,
})
  } catch (err) {
    // 卡片从未乐观移动，数据只在成功后重读 -> 天然归位原阶段
    stageError.value = `${err instanceof Error ? err.message : String(err)}（卡片保持/归位原阶段，未发生部分迁移）`
  } finally {
    stageSaving.value = false
  }
}

function openRename(opp: Row) {
  renameTarget.value = opp
  renameValue.value = str(opp, 'name')
  renameOpen.value = true
}

async function submitRename() {
  const target = renameTarget.value
  if (!target || !renameValue.value.trim()) return
  await ctx.runAction('opp.update', () => crmB2Api.patchOpportunity(str(target, 'id'), { name: renameValue.value.trim() }, Number(target.row_version || 1)), {
    successText: '商机名称已更新（PatchOpportunity 仅允许 name，归属 owner_id 禁改）',
    onSuccess: async () => {
      renameOpen.value = false
      await loadAll()
    },
  })
}

function openOppAction(opp: Row, kind: 'pause' | 'activate' | 'lose') {
  const map = {
    pause: { act: 'sm0223-1-a01', ruleId: 'opp.pause', label: '暂停商机', kind: 'pause' as const },
    activate: { act: 'sm0223-1-a02', ruleId: 'opp.activate', label: '激活商机', kind: 'pause' as const },
    lose: { act: 'sm0223-1-a06', ruleId: 'opp.lose', label: '商机输单', kind: 'lose' as const },
  }
  actTarget.value = { row: opp, ...map[kind] }
  actReason.value = ''
  actResumeDate.value = ''
  actLossReason.value = LOSS_REASONS[0]
  actOpen.value = true
}

async function submitOppAction() {
  if (!actTarget.value) return
  const { row, act, ruleId, label, kind } = actTarget.value
  let reason = actReason.value.trim()
  if (kind === 'lose') {
    reason = reason ? `【${actLossReason.value}】${reason}` : actLossReason.value
  } else if (act === 'sm0223-1-a01') {
    if (!actResumeDate.value) {
      ElMessage.warning('暂停商机须填写计划恢复日期或恢复计划说明（ReasonOnly 契约下并入 reason 文本）')
      return
    }
    reason = `计划恢复日期：${actResumeDate.value}；${reason || '暂停推进等待客户窗口'}`
  }
  await ctx.runTransition(ruleId, {
  resource: 'crm-opportunity',
  id: str(row, 'id'),
  row: row,
  send: (v: number) => crmB2Api.oppAction(str(row, 'id'), act, reason, v),
  onSuccess: async () => {
      actOpen.value = false
      await loadAll()
    },
})
}

function openDetail(opp: Row) {
  detailOpp.value = opp
  detailOpen.value = true
}
</script>

<template>
  <div class="page-wrap">
    <PageHeader title="商机看板与阶段推进" ui-code="UI-02-10" description="拖拽只做本地目标预览，弹窗补齐跳阶理由/资料后由 API-02-016 服务端校验落库；手工成交 won 禁止，成交金额与预计金额分列">
      <template #breadcrumb>员工 PC 后台 / CRM 客户管理 / 商机看板与阶段推进</template>
      <template #actions>
        <el-button :loading="loading" @click="loadAll">刷新看板</el-button>
        <ActionButton rule-id="opp.create" label="新建商机" test-id="create-opp-btn" @click="openCreate" />
      </template>
    </PageHeader>

    <ContractGapAlert :codes="['B2-FE-G10', 'B2-FE-G12', 'B2-FE-G13']" />
    <el-alert v-if="!openStages.length && !loading" type="info" :closable="false" show-icon title="当前未读取到 open 阶段字典" description="阶段泳道列按可见商机的 stage_id 合成展示；新建与推进阶段仍可直接填写 stage_id UUID（服务端校验阶段有效性与权限）。" />

    <div class="panel query-bar" style="margin-bottom: 0">
      <el-select v-model="pipelineFilter" clearable placeholder="全部流程（按阶段归属筛选）" style="width: 240px">
        <el-option v-for="p in pipelines" :key="str(p, 'id')" :label="str(p, 'name')" :value="str(p, 'id')" />
      </el-select>
      <el-select v-model="stateFilter" clearable placeholder="商机生命周期 state" class="small" style="width: 170px">
        <el-option v-for="s in ['open', 'paused', 'won', 'lost']" :key="s" :label="enumLabel(s)" :value="s" />
      </el-select>
      <el-input v-model="keyword" clearable placeholder="搜索商机名称 / 编号" style="width: 230px" />
    </div>

    <ErrorBanner :error="error" @close="error = null" @retry="loadAll" />

    <!-- 看板：内部横向滚动，不引起整页溢出 -->
    <div class="kanban-scroll" data-test="opp-kanban-board" v-loading="loading">
      <div class="kanban-inner">
        <div
          v-for="stage in boardStages"
          :key="str(stage, 'id')"
          class="kanban-col"
          :data-stage-id="str(stage, 'id')"
          @dragover.prevent
          @drop="onDropStage($event, stage)"
        >
          <div class="kanban-head">
            <div><strong>{{ stage.name }}</strong> <span class="muted" style="font-size: 12px">{{ ratioToPercentText(stage.probability) }}</span></div>
            <div class="muted" style="font-size: 12px; margin-top: 4px">
              {{ columnCards(str(stage, 'id')).length }} 单 · 预计合计 {{ formatMoney(sumVisibleDecimals(columnCards(str(stage, 'id')), 'expected').sum) }}
              <span v-if="sumVisibleDecimals(columnCards(str(stage, 'id')), 'expected').maskedCount" class="text-danger">（含 {{ sumVisibleDecimals(columnCards(str(stage, 'id')), 'expected').maskedCount }} 个掩码金额未计入）</span>
            </div>
          </div>

          <div class="kanban-cards">
            <div
              v-for="opp in columnCards(str(stage, 'id'))"
              :key="str(opp, 'id')"
              class="opp-card"
              draggable="true"
              :data-test="`opp-card-${opp.id}`"
              @dragstart="onDragStart($event, opp)"
              @click="openDetail(opp)"
            >
              <div class="actions-row" style="justify-content: space-between">
                <strong style="font-size: 13px">{{ opp.name }}</strong>
                <StatusPill :value="opp.state" :label="enumLabel(opp.state)" />
              </div>
              <div class="muted" style="font-size: 12px; margin-top: 4px">{{ customerName(opp.customer_id) }}</div>
              <div style="margin-top: 8px; font-size: 13px">预计金额：<RecordField field="expected" :value="opp.expected" /></div>
              <div class="muted" style="font-size: 12px">成交金额：—（B3 生效合同接入前不把预计额当成交额）</div>
              <div class="actions-row" style="margin-top: 8px; gap: 4px" @click.stop>
                <el-button v-if="nextOpenStageId(str(stage, 'id'))" size="small" link type="primary" @click="openStagePreview(opp, nextOpenStageId(str(stage, 'id')))">推进阶段</el-button>
                <ActionButton v-else rule-id="opp.stage" label="推进阶段（输入目标阶段）" link size="small" @click="openStagePreview(opp, '')" />
                <ActionButton rule-id="opp.update" label="改名" link size="small" @click="openRename(opp)" />
                <el-button v-if="str(opp, 'state') === 'open'" size="small" link @click="openOppAction(opp, 'pause')">暂停</el-button>
                <el-button v-if="str(opp, 'state') === 'paused'" size="small" link type="success" @click="openOppAction(opp, 'activate')">激活</el-button>
                <el-button v-if="str(opp, 'state') === 'open' || str(opp, 'state') === 'paused'" size="small" link type="danger" @click="openOppAction(opp, 'lose')">输单</el-button>
              </div>
            </div>
          </div>
          <div v-if="!columnCards(str(stage, 'id')).length" class="col-empty">拖拽商机到此处仅预览目标，确认资料后落库</div>
        </div>

        <!-- won 结局只读列：禁止拖入 -->
        <div v-for="w in wonStages" :key="str(w, 'id')" class="kanban-col terminal-won" data-test="opp-won-column">
          <div class="kanban-head">
            <strong>{{ w.name }}（won 结局只读）</strong>
            <div class="muted" style="font-size: 11px; margin-top: 4px">仅合同生效触发 · 禁止拖入或手工确认</div>
          </div>
          <el-button size="small" disabled style="margin: 8px">不可拖入赢单列（02_016_WON）</el-button>
          <div class="kanban-cards" @drop.prevent @dragover.prevent>
            <div v-for="opp in columnCards(str(w, 'id'))" :key="str(opp, 'id')" class="opp-card" draggable="false" @click="openDetail(opp)">
              <strong>{{ opp.name }}</strong>
              <div class="muted" style="font-size: 12px">{{ customerName(opp.customer_id) }}</div>
              <div style="font-size: 12px; margin-top: 4px">预计：{{ isMaskedValue(opp.expected) ? '已掩码' : formatMoney(opp.expected) }} · 合同成交额：B3 回写</div>
            </div>
          </div>
        </div>

        <!-- lost 结局列 -->
        <div v-for="l in lostStages" :key="str(l, 'id')" class="kanban-col terminal-lost">
          <div class="kanban-head">
            <strong>{{ l.name }}（lost）</strong>
            <div class="muted" style="font-size: 11px; margin-top: 4px">输单不影响客户主档与其他商机</div>
          </div>
          <div class="kanban-cards">
            <div v-for="opp in columnCards(str(l, 'id'))" :key="str(opp, 'id')" class="opp-card" @click="openDetail(opp)">
              <strong>{{ opp.name }}</strong>
              <div class="text-danger" style="font-size: 12px; margin-top: 4px">输单原因：{{ opp.loss_reason || '—' }}</div>
            </div>
          </div>
        </div>
      </div>
    </div>

    <!-- 新建商机 -->
    <el-dialog v-model="createOpen" title="新建商机（API-02-015）" width="620px" style="max-width: calc(100vw - 32px)" data-test="create-opp-dialog">
      <div v-if="createError" class="field-error-msg" role="alert" data-test="opp-create-error">{{ createError }}</div>
      <el-form label-position="top" style="margin-top: 10px" @submit.prevent="submitCreate">
        <el-form-item label="所属客户 customer_id（创建后不可更换）" required>
          <el-select v-model="createForm.customer_id" filterable style="width: 100%" data-test="opp-customer-select">
            <el-option v-for="c in customers.filter((x) => !x.deleted_at)" :key="str(c, 'id')" :value="str(c, 'id')" :label="`${str(c, 'code')} · ${str(c, 'name')}`" />
          </el-select>
        </el-form-item>
        <el-form-item label="商机名称 name" required><el-input v-model="createForm.name" maxlength="180" data-test="opp-name-input" /></el-form-item>
        <div style="display: grid; grid-template-columns: 1fr 1fr; gap: 12px">
          <el-form-item label="商机类型 kind" required><el-select v-model="createForm.kind" style="width: 100%"><el-option v-for="k in OPP_KIND_OPTIONS" :key="k.value" :label="k.label" :value="k.value" /></el-select></el-form-item>
          <el-form-item label="来源 source" required><el-input v-model="createForm.source" maxlength="64" /></el-form-item>
        </div>
        <div style="display: grid; grid-template-columns: 1fr 1fr; gap: 12px">
          <el-form-item label="起始阶段 stage_id（须 outcome=open）" required>
            <el-select v-if="openStages.length" v-model="createForm.stage_id" style="width: 100%" data-test="opp-stage-select">
              <el-option v-for="s in openStages" :key="str(s, 'id')" :value="str(s, 'id')" :label="str(s, 'name')" />
            </el-select>
            <el-input v-else v-model="createForm.stage_id" class="mono" data-test="opp-stage-id-input" placeholder="输入启用初始阶段 stage_id UUID（阶段字典为空时兜底）" />
          </el-form-item>
          <el-form-item label="预计金额 expected（十进制文本）" required><el-input v-model="createForm.expected" class="mono" data-test="opp-expected-input" /></el-form-item>
        </div>
      </el-form>
      <template #footer>
        <el-button @click="createOpen = false">取消</el-button>
        <ActionButton rule-id="opp.create" label="创建商机" :loading="createSaving" test-id="submit-opp-btn" @click="submitCreate" />
      </template>
    </el-dialog>

    <!-- 阶段推进确认抽屉 -->
    <el-drawer v-model="stageOpen" title="阶段推进确认（本地预览未落库）" size="560px" data-test="stage-advance-drawer">
      <VersionConflictCard :info="ctx.conflict.value" @close="ctx.conflict.value = null" />

      <template v-if="stageOpp">
        <div v-if="!stages.length" style="margin-bottom: 12px">
          <el-input v-model="stageTargetId" class="mono" placeholder="输入目标 stage_id UUID（阶段字典为空时兜底）" data-test="stage-target-id-input" />
        </div>
        <div class="diff-grid" style="margin-bottom: 14px">
          <div class="diff-box"><h4>当前阶段</h4><p>{{ str(stages.find((s) => str(s, 'id') === str(stageOpp, 'stage_id')) || {}, 'name') || '阶段 ' + str(stageOpp, 'stage_id').slice(0, 8) + '…' }}</p></div>
          <div class="diff-box" style="border-color: #1553c7"><h4>目标预览阶段</h4><p style="color: #1553c7; font-weight: 700">{{ stageTargetStage?.name || '请输入目标阶段 ID' }}</p></div>
        </div>
        <el-descriptions :column="1" size="small" border style="margin-bottom: 12px">
          <el-descriptions-item label="跳过失序允许">{{ stageTargetStage?.skip_allowed ? '允许跳过（仍需说明理由）' : '不允许跳过' }}</el-descriptions-item>
          <el-descriptions-item label="必做资料条件 required_data">{{ JSON.stringify(stageTargetStage?.required_data || {}) }}</el-descriptions-item>
          <el-descriptions-item label="商机状态限制">仅 state=open 可推进；结局 won 不可手工进入</el-descriptions-item>
        </el-descriptions>
        <div v-if="stageError" class="field-error-msg" role="alert" data-test="stage-advance-error">{{ stageError }}</div>
        <el-form label-position="top" @submit.prevent="submitStageAdvance">
          <el-form-item label="证据文件 evidence_ids（可填受控已核验文件 UUID，逗号分隔）"><el-input v-model="stageEvidenceText" class="mono" placeholder="可选，UUID 逗号分隔" /></el-form-item>
          <el-form-item label="跳阶 / 退回 / 输单理由 reason（跳阶或输单必填，≤500 字）">
            <el-input v-model="stageReason" type="textarea" :rows="3" maxlength="500" show-word-limit data-test="stage-reason-input" />
          </el-form-item>
        </el-form>
      </template>
      <template #footer>
        <el-button @click="stageOpen = false">取消（保持原阶段）</el-button>
        <ActionButton rule-id="opp.stage" label="确认提交阶段推进" :loading="stageSaving" test-id="submit-stage-btn" @click="submitStageAdvance" />
      </template>
    </el-drawer>

    <!-- 修改名称 -->
    <el-dialog v-model="renameOpen" title="修改商机基础资料（API-02-033 仅 name）" width="480px">
      <el-input v-model="renameValue" maxlength="180" placeholder="新商机名称" />
      <p class="muted" style="font-size: 12px; margin-top: 8px">负责人变更接口未开放（TBD-30）：仅可通过「调岗/离职交接」入口发起组织交接，或待日常转移契约补齐。</p>
      <template #footer>
        <el-button @click="renameOpen = false">取消</el-button>
        <el-button type="primary" :disabled="!renameValue.trim()" @click="submitRename">保存名称</el-button>
      </template>
    </el-dialog>

    <!-- 暂停/激活/输单 -->
    <el-dialog v-model="actOpen" :title="actTarget?.label || ''" width="520px">
      <VersionConflictCard :info="ctx.conflict.value" @close="ctx.conflict.value = null" />

      <el-form label-position="top" @submit.prevent="submitOppAction">
        <el-form-item v-if="actTarget?.act === 'sm0223-1-a01'" label="计划恢复日期 resume_on（并入 reason 文本）" required>
          <el-date-picker v-model="actResumeDate" type="date" value-format="YYYY-MM-DD" style="width: 100%" placeholder="选择恢复日期" />
        </el-form-item>
        <el-form-item v-if="actTarget?.kind === 'lose'" label="输单原因类别" required>
          <el-select v-model="actLossReason" style="width: 100%"><el-option v-for="r in LOSS_REASONS" :key="r" :label="r" :value="r" /></el-select>
        </el-form-item>
        <el-form-item label="补充说明 / 原因分析" :required="actTarget?.kind === 'lose'">
          <el-input v-model="actReason" type="textarea" :rows="3" maxlength="400" placeholder="如竞争对手报价、重新联系计划等（原因类别自动并入）" data-test="opp-act-reason" />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="actOpen = false">取消</el-button>
        <el-button type="primary" data-test="submit-opp-act" @click="submitOppAction">确认提交</el-button>
      </template>
    </el-dialog>

    <!-- 详情与轨迹 -->
    <el-drawer v-model="detailOpen" :title="`商机详情 · ${str(detailOpp, 'code')}`" size="680px">
      <template v-if="detailOpp">
        <el-descriptions :column="2" size="small" border>
          <el-descriptions-item label="名称">{{ detailOpp.name }}</el-descriptions-item>
          <el-descriptions-item label="状态">{{ enumLabel(detailOpp.state) }}</el-descriptions-item>
          <el-descriptions-item label="客户">{{ customerName(detailOpp.customer_id) }}</el-descriptions-item>
          <el-descriptions-item label="阶段">{{ str(stages.find((s) => str(s, 'id') === str(detailOpp, 'stage_id')) || {}, 'name') }}</el-descriptions-item>
          <el-descriptions-item label="预计金额"><RecordField field="expected" :value="detailOpp.expected" /></el-descriptions-item>
          <el-descriptions-item label="成交概率">{{ ratioToPercentText(detailOpp.probability) }}</el-descriptions-item>
          <el-descriptions-item label="负责人 owner_id"><span class="mono">{{ detailOpp.owner_id }}</span></el-descriptions-item>
          <el-descriptions-item label="赢单时间 won_at">{{ formatDateTime(str(detailOpp, 'won_at')) }}</el-descriptions-item>
        </el-descriptions>
        <div class="actions-row" style="margin-top: 12px">
          <el-button size="small" plain @click="router.push({ path: '/org/handovers' })">发起调岗/离职交接（含商机交接核对）</el-button>
          <el-button size="small" plain @click="router.push({ path: '/crm/quotes', query: { opportunity: str(detailOpp, 'id') } })">查看/编制该商机报价</el-button>
        </div>
        <el-divider content-position="left">阶段轨迹 crm_stage_event</el-divider>
        <div v-for="ev in stageEvents.filter((x) => str(x, 'opportunity_id') === str(detailOpp, 'id'))" :key="str(ev, 'id')" style="font-size: 12px; padding: 6px 0; border-bottom: 1px solid #eee">
          {{ formatDateTime(str(ev, 'occurred_at')) }}：{{ str(ev, 'prior_id') ? str(stages.find((s) => str(s, 'id') === str(ev, 'prior_id')) || {}, 'name') : '起始' }} → {{ str(stages.find((s) => str(s, 'id') === str(ev, 'next_id')) || {}, 'name') }}（原因：{{ ev.reason || '—' }}）
        </div>
        <el-divider content-position="left">意向产品 crm_opp_product（只读，手工编辑接口 TBD-22）</el-divider>
        <p class="muted" style="font-size: 12px">{{ oppProducts.filter((p) => str(p, 'opportunity_id') === str(detailOpp, 'id')).length }} 条产品关联记录</p>
      </template>
    </el-drawer>
  </div>
</template>

<style scoped>
.kanban-scroll {
  overflow-x: auto;
  width: 100%;
  padding-bottom: 10px;
}
.kanban-inner {
  display: flex;
  gap: 12px;
  min-width: max-content;
}
.kanban-col {
  width: 288px;
  flex: 0 0 288px;
  background: #eef2f9;
  border-radius: 10px;
  padding: 10px;
  min-height: 340px;
}
.kanban-col.terminal-won {
  background: #e9f7ef;
}
.kanban-col.terminal-lost {
  background: #f5f5f5;
}
.kanban-head {
  position: sticky;
  top: 0;
  padding: 4px 4px 10px;
  border-bottom: 1px solid #dde5f2;
  margin-bottom: 10px;
}
.kanban-cards {
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.opp-card {
  background: #fff;
  border: 1px solid #e1e8f5;
  border-radius: 8px;
  padding: 10px 12px;
  cursor: pointer;
}
.opp-card:hover {
  border-color: #1553c7;
}
.col-empty {
  font-size: 12px;
  color: #7b8aa0;
  text-align: center;
  padding: 22px 6px;
  border: 1px dashed #cfd8e6;
  border-radius: 6px;
}
</style>
