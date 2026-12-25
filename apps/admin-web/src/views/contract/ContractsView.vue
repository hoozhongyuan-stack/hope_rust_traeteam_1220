<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { ElMessage } from 'element-plus'
import PageHeader from '@/components/PageHeader.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import B3ActionDialog, { type B3ActionPayload } from '@/components/b3/B3ActionDialog.vue'
import VersionConflictCard from '@/components/b2/VersionConflictCard.vue'
import { useSessionStore } from '@/stores/session'
import { useB3Context } from '@/composables/b3Context'
import { ctApi } from '@/lib/apiB3'
import { str, type Row } from '@/lib/b2Types'
import { isMaskedValue } from '@/lib/mask'
import {
  A4_PAYMENT_NOTE,
  ARCHIVED_NOT_SET,
  DEFERRED_FEATURES,
  TBD_40_CONFIRM_NOTE,
  b3Tone,
  buildActionBody,
  buildContractBody,
  contractActions,
  contractStatusBand,
  deliveryLabel,
  derivedStatusText,
  describeB3Error,
  errText,
  firstPaymentGate,
  hasMaskedAmount,
  jobActions,
  jobStateLabel,
  legalLabel,
  moneyOrMasked,
  paymentTermFacts,
  signLabel,
  signReviewBlockReason,
  textOrMasked,
  versionLabel,
  type B3ActionOption,
} from '@/lib/b3Logic'

const session = useSessionStore()
const ctx = useB3Context()
const route = useRoute()
const router = useRouter()

const filters = reactive({ entityId: '', customerId: '', signState: '' })
const items = ref<Row[]>([])
const hasMore = ref(false)
const nextCursor = ref<string | null>(null)
const loading = ref(false)
const loadedOnce = ref(false)
const listError = ref<unknown>(null)
const denied = ref(false)

const selectedId = ref('')
const detail = ref<Row | null>(null)
const detailError = ref('')
const detailForbidden = ref('')
const detailLoading = ref(false)
const versions = ref<Row[]>([])
const signs = ref<Row[]>([])
const lines = ref<Row[]>([])
const jobs = ref<Row[]>([])
const members = ref<Row[]>([])
const events = ref<Row[]>([])
const basisList = ref<Row[]>([])
const quoteUses = ref<Row[]>([])

const createVisible = ref(false)
const formError = ref('')
const saving = ref(false)
const form = reactive({
  entityId: '',
  customerId: '',
  title: '',
  kind: '软件销售',
  source: '直接创建',
  opportunityId: '',
  parentId: '',
  templateId: '',
})

const titleEditing = ref(false)
const titleDraft = ref('')
const titleError = ref('')
const titleSaving = ref(false)

const actionDialog = reactive({
  visible: false,
  row: null as Row | null,
  option: null as B3ActionOption | null,
  kind: 'contract' as 'contract' | 'job',
})

const canCreate = () => ctx.canDo('ct.contract.create')
const canUpdate = () => ctx.canDo('ct.contract.update')

const activeVersion = computed<Row | null>(() => {
  if (!versions.value.length) return null
  const act = versions.value.find((v) => str(v, 'state') === 'active')
  if (act) return act
  return [...versions.value].sort((a, b) => Number(b.revision || 0) - Number(a.revision || 0))[0] || null
})

const anyMaskedAmount = computed(() => Boolean(detail.value && hasMaskedAmount(detail.value)) || Boolean(activeVersion.value && hasMaskedAmount(activeVersion.value)))

const registrantAccountBySign = computed<Record<string, string>>(() => {
  const map: Record<string, string> = {}
  for (const e of events.value) {
    if (str(e, 'kind') !== 'sign') continue
    const f = e.facts && typeof e.facts === 'object' && !Array.isArray(e.facts) ? (e.facts as Row) : {}
    const sid = str(f, 'signature_id')
    const actor = str(e, 'actor_id')
    if (sid && actor) map[sid] = actor
  }
  return map
})
const signReviewReason = computed(() =>
  signReviewBlockReason(signs.value, {
    ownerEmployeeId: detail.value ? str(detail.value, 'owner_id') : '',
    meEmployeeId: session.me?.employee_id || '',
    meAccountId: session.me?.account_id || '',
    registrantAccountBySign: registrantAccountBySign.value,
  }),
)
const firstPaymentGateInfo = computed(() => firstPaymentGate(activeVersion.value, detail.value, basisList.value))

const actions = computed<B3ActionOption[]>(() => {
  if (!detail.value) return []
  return contractActions(detail.value, {
    hasLockedVersion: versions.value.some((v) => str(v, 'state') === 'locked'),
    signCompleteBlockReason: signReviewReason.value,
    effectBlockReason: firstPaymentGateInfo.value.blocked ? firstPaymentGateInfo.value.reason : '',
  })
})

const facts = computed(() => paymentTermFacts(activeVersion.value, detail.value))

const band = computed(() => (detail.value ? contractStatusBand(detail.value) : []))

function queryOf(cursor?: string | null): Record<string, string | number> {
  const q: Record<string, string | number> = { limit: 20 }
  if (filters.entityId.trim()) q.entity_id = filters.entityId.trim()
  if (filters.customerId.trim()) q.customer_id = filters.customerId.trim()
  if (filters.signState) q.sign_state = filters.signState
  if (cursor) q.cursor = cursor
  return q
}

async function load(reset = true) {
  if (!session.can('API-03-036')) {
    denied.value = true
    items.value = []
    return
  }
  denied.value = false
  loading.value = true
  listError.value = null
  try {
    const res = await ctApi.listContracts(queryOf(reset ? null : nextCursor.value))
    items.value = reset ? res.items : [...items.value, ...res.items]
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
  filters.entityId = ''
  filters.customerId = ''
  filters.signState = ''
  void load(true)
}

function clearDetail() {
  selectedId.value = ''
  detail.value = null
  detailError.value = ''
  detailForbidden.value = ''
  versions.value = []
  signs.value = []
  lines.value = []
  jobs.value = []
  members.value = []
  events.value = []
  basisList.value = []
  quoteUses.value = []
  titleEditing.value = false
}

async function loadChildren(contractId: string) {
  const vRes = await ctApi.listVersions({ contract_id: contractId, limit: 50 }).catch(() => ({ items: [] as Row[] }))
  // 列表列不含金额/收款节点，逐版本取详情以正确展示固定额、收款节点触发事实与掩码策略
  versions.value = await Promise.all(vRes.items.map((v) => ctApi.getVersion(str(v, 'id')).catch(() => v)))
  const ver = activeVersion.value
  if (ver) {
    const vid = str(ver, 'id')
    const [lRes, mRes, eRes, bRes, sRes] = await Promise.all([
      ctApi.listLines({ version_id: vid, limit: 100 }).catch(() => ({ items: [] as Row[] })),
      ctApi.listMembers({ contract_id: contractId, limit: 50 }).catch(() => ({ items: [] as Row[] })),
      ctApi.listEvents({ version_id: vid, limit: 50 }).catch(() => ({ items: [] as Row[] })),
      ctApi.listBasis({ version_id: vid, limit: 50 }).catch(() => ({ items: [] as Row[] })),
      ctApi.listSigns({ version_id: vid, limit: 50 }).catch(() => ({ items: [] as Row[] })),
    ])
    lines.value = lRes.items
    members.value = mRes.items
    events.value = eRes.items
    basisList.value = bRes.items
    signs.value = await Promise.all(sRes.items.map((sg) => ctApi.getSign(str(sg, 'id')).catch(() => sg)))
    const jobLists = await Promise.all(
      lines.value.map(async (l) => {
        const lid = str(l, 'id')
        const r = await ctApi.listJobs({ line_id: lid, limit: 50 }).catch(() => ({ items: [] as Row[] }))
        const detailed = await Promise.all(r.items.map((j) => ctApi.getJob(str(j, 'id')).catch(() => j)))
        return detailed
      }),
    )
    jobs.value = jobLists.flat()
    const uses: Row[] = []
    for (const l of lines.value) {
      const r = await ctApi.listQuoteUses({ line_id: str(l, 'id'), limit: 20 }).catch(() => ({ items: [] as Row[] }))
      uses.push(...r.items)
    }
    quoteUses.value = uses
  } else {
    lines.value = []
    signs.value = []
    events.value = []
    basisList.value = []
    jobs.value = []
    quoteUses.value = []
    const mRes = await ctApi.listMembers({ contract_id: contractId, limit: 50 }).catch(() => ({ items: [] as Row[] }))
    members.value = mRes.items
  }
}

/** 仅当对象在可见列表内才打开详情；不可见对象不直发详情请求（跨主体/跨客户不泄露存在性）。 */
async function openDetail(id: string, fromList = true) {
  detailError.value = ''
  detailForbidden.value = ''
  if (!fromList || !items.value.some((r) => str(r, 'id') === id)) {
    clearDetail()
    detailForbidden.value = '对象不存在或不可见（未出现在当前账号可见合同列表中，不发起详情请求）。'
    return
  }
  if (!session.can('API-03-048')) {
    clearDetail()
    detailForbidden.value = '当前账号缺少 API-03-048（合同主档详情读取），不发起详情请求。'
    return
  }
  selectedId.value = id
  detailLoading.value = true
  try {
    detail.value = await ctApi.getContract(id)
    await loadChildren(id)
    titleDraft.value = str(detail.value, 'title')
    titleEditing.value = false
  } catch (err) {
    detail.value = null
    detailError.value = describeB3Error(err as { status?: number; code?: string; message?: string })
  } finally {
    detailLoading.value = false
  }
}

async function refreshDetail() {
  if (!selectedId.value) return
  await openDetail(selectedId.value, true)
}

function openCreate() {
  if (!canCreate()) {
    ElMessage.warning('当前账号缺少 API-03-002（起草合同）权限点。')
    return
  }
  formError.value = ''
  form.entityId = ''
  form.customerId = ''
  form.title = ''
  form.kind = '软件销售'
  form.source = '直接创建'
  form.opportunityId = ''
  form.parentId = ''
  form.templateId = ''
  createVisible.value = true
}

async function submitCreate() {
  formError.value = ''
  const built = buildContractBody({
    entityId: form.entityId,
    customerId: form.customerId,
    title: form.title,
    kind: form.kind,
    source: form.source,
    opportunityId: form.opportunityId,
    parentId: form.parentId,
    templateId: form.templateId,
  })
  if (!built.ok) {
    formError.value = built.error || '表单校验未通过'
    return
  }
  saving.value = true
  try {
    const res = await ctx.runWrite<Row>({
      ruleId: 'ct.contract.create',
      resource: 'ct-contract',
      id: '',
      row: { row_version: 1 },
      send: () => ctApi.createContract(built.body),
      successText: '合同已起草（初始：未签 / 草稿 / 待履约；不触发赢单与应收）',
      throwOnError: true,
    })
    createVisible.value = false
    await load(true)
    const newId = res ? str(res, 'contract_id') : ''
    if (newId && items.value.some((r) => str(r, 'id') === newId)) {
      await openDetail(newId, true)
    }
  } catch (err) {
    formError.value = describeB3Error(err as { status?: number; code?: string; message?: string })
  } finally {
    saving.value = false
  }
}

function startEditTitle() {
  if (!detail.value) return
  titleDraft.value = str(detail.value, 'title')
  titleError.value = ''
  titleEditing.value = true
}

async function saveTitle() {
  if (!detail.value) return
  const id = str(detail.value, 'id')
  titleError.value = ''
  const original = detail.value.title
  if (isMaskedValue(original)) {
    titleError.value = '当前标题为服务端掩码值，禁止把掩码回填提交；请刷新后使用非掩码字段编辑。'
    return
  }
  const next = titleDraft.value.trim()
  if (!next || next === String(original ?? '').trim()) {
    titleError.value = '请至少修改标题（或取消编辑）；未变更字段不会提交（服务端拒绝空变更 422 03_012_EMPTY）。'
    return
  }
  titleSaving.value = true
  try {
    await ctx.runWrite({
      ruleId: 'ct.contract.update',
      resource: 'ct-contract',
      id,
      row: detail.value,
      localBody: { title: original },
      labels: { title: '合同标题 title' },
      send: (version) => ctApi.patchContract(id, { title: next }, version),
      successText: '合同标题已更新（仅提交变更字段 title）',
      throwOnError: true,
      onSuccess: async () => {
        titleEditing.value = false
        await refreshDetail()
        await load(true)
      },
    })
  } catch (err) {
    titleError.value = describeB3Error(err as { status?: number; code?: string; message?: string })
  } finally {
    titleSaving.value = false
  }
}

function openAction(row: Row, option: B3ActionOption, kind: 'contract' | 'job') {
  if (!ctx.canDo(option.ruleId)) {
    ElMessage.warning(ctx.decisionOf(option.ruleId).reason)
    return
  }
  actionDialog.row = row
  actionDialog.option = option
  actionDialog.kind = kind
  actionDialog.visible = true
}

async function submitAction(payload: B3ActionPayload) {
  const row = actionDialog.row
  const option = actionDialog.option
  if (!row || !option) return
  const built = buildActionBody({
    reason: payload.reason,
    evidenceText: payload.evidence_ids.join(','),
    approvalId: payload.approval_id || '',
    until: payload.until || '',
    conclusion: payload.conclusion || '',
  })
  if (!built.ok) throw new Error(built.error || '表单校验未通过')
  const id = str(row, 'id')
  if (actionDialog.kind === 'job') {
    const doneJob = await ctx.runWrite({
      ruleId: option.ruleId,
      resource: 'ct-delivery-job',
      id,
      row,
      localBody: { state: row.state },
      send: (version) => ctApi.transition('ct-delivery-job', id, option.act, built.body, version),
      successText: `${option.label}成功（SM0311-1 ${option.act}）`,
      throwOnError: true,
      onSuccess: async () => {
        await refreshDetail()
      },
    })
    if (doneJob === undefined) throw new Error('__B3_VERSION_HANDLED__')
    return
  }
  const done = await ctx.runWrite({
    ruleId: option.ruleId,
    resource: 'ct-contract',
    id,
    row: detail.value && str(detail.value, 'id') === id ? detail.value : row,
    localBody: {
      title: detail.value?.title,
      sign_state: detail.value?.sign_state,
      legal_state: detail.value?.legal_state,
      delivery_state: detail.value?.delivery_state,
    },
    send: (version) => ctApi.transition('ct-contract', id, option.act, built.body, version),
    successText: `${option.label}成功（${option.act}）`,
    throwOnError: true,
    onSuccess: async () => {
      await refreshDetail()
      await load(true)
    },
  })
  if (done === undefined) throw new Error('__B3_VERSION_HANDLED__')
}

function goto(path: string, contractId: string) {
  void router.push({ path, query: { contract_id: contractId } })
}

onMounted(async () => {
  await load(true)
  const focus = typeof route.query.focus === 'string' ? route.query.focus : ''
  if (focus) await openDetail(focus, true)
})
</script>

<template>
  <div class="b3-page">
    <PageHeader
      title="合同台账及全景"
      ui-code="UI-03-02"
      description="顶部条件、合同表、详情状态带与履约待办；起草/改名与 SM0302-1～3、SM0311-1 人工动作"
      extra-meta="REQ-03-1.1～1.5 / API-03-002/012/015～026/032～034/036/048"
    >
      <template #actions>
        <el-button type="primary" data-test="ct-create" :disabled="!canCreate()" @click="openCreate">起草合同</el-button>
      </template>
    </PageHeader>

    <el-alert v-if="denied" type="error" :closable="false" show-icon data-test="ct-denied" title="当前账号无合同台账访问权限（API-03-036），未发起任何业务请求。" />

    <el-card shadow="never" style="margin-bottom: 12px">
      <div class="b3-filters">
        <el-input v-model="filters.entityId" placeholder="本方主体 entity_id" class="mono" data-test="ct-filter-entity" style="width: 240px" />
        <el-input v-model="filters.customerId" placeholder="客户 customer_id" class="mono" data-test="ct-filter-customer" style="width: 240px" />
        <el-select v-model="filters.signState" placeholder="签署状态" clearable data-test="ct-filter-sign" style="width: 140px">
          <el-option label="未签 unsigned" value="unsigned" />
          <el-option label="部分 partial" value="partial" />
          <el-option label="签齐 signed" value="signed" />
        </el-select>
        <el-button type="primary" data-test="ct-search" @click="load(true)">查询</el-button>
        <el-button data-test="ct-reset" @click="resetFilters">重置筛选</el-button>
      </div>
      <p class="muted" style="font-size: 12px; margin: 8px 0 0">
        正式需求要求的经办人/产品/类型/期限筛选与合同报表未定义（TBD-48），本页按现有 entity_id / customer_id / sign_state 三项筛选；报表归 B6。
      </p>
    </el-card>

    <VersionConflictCard :info="ctx.conflict.value" @close="ctx.conflict.value = null" />

    <el-alert v-if="listError" type="error" :closable="false" show-icon :title="errText(listError)" style="margin-bottom: 12px" data-test="ct-list-error" />

    <el-card shadow="never" style="margin-bottom: 12px">
      <el-table v-loading="loading" :data="items" size="small" border data-test="ct-table">
        <el-table-column label="合同号" min-width="170">
          <template #default="{ row }"><span class="mono" data-test="ct-row-no">{{ row.contract_no }}</span></template>
        </el-table-column>
        <el-table-column label="标题" min-width="200">
          <template #default="{ row }"><span data-test="ct-row-title">{{ row.title }}</span></template>
        </el-table-column>
        <el-table-column prop="kind" label="类型" width="100" />
        <el-table-column label="签署" width="90">
          <template #default="{ row }"><el-tag size="small" :type="b3Tone(row.sign_state)">{{ signLabel(row.sign_state) }}</el-tag></template>
        </el-table-column>
        <el-table-column label="法律" width="90">
          <template #default="{ row }"><el-tag size="small" :type="b3Tone(row.legal_state)">{{ legalLabel(row.legal_state) }}</el-tag></template>
        </el-table-column>
        <el-table-column label="履约" width="100">
          <template #default="{ row }"><el-tag size="small" :type="b3Tone(row.delivery_state)">{{ deliveryLabel(row.delivery_state) }}</el-tag></template>
        </el-table-column>
        <el-table-column label="主体/客户" min-width="170">
          <template #default="{ row }">
            <div class="mono" style="font-size: 11px">主体 {{ String(row.entity_id || '').slice(0, 8) }}…</div>
            <div class="mono" style="font-size: 11px">客户 {{ String(row.customer_id || '').slice(0, 8) }}…</div>
          </template>
        </el-table-column>
        <el-table-column prop="row_version" label="版本" width="70" />
        <el-table-column label="操作" width="120" fixed="right">
          <template #default="{ row }">
            <el-button size="small" type="primary" link :data-test="`ct-open-${row.id}`" @click="openDetail(row.id, true)">查看全景</el-button>
          </template>
        </el-table-column>
      </el-table>

      <EmptyBlock
        v-if="loadedOnce && !items.length && !loading"
        :filter-empty="Boolean(filters.entityId || filters.customerId || filters.signState)"
        description="暂无合同"
        :can-create="canCreate()"
        create-label="起草合同"
        @clear="resetFilters"
        @create="openCreate"
      />

      <div v-if="hasMore" style="margin-top: 10px; text-align: center">
        <el-button :loading="loading" data-test="ct-load-more" @click="loadMore">加载更多</el-button>
      </div>
    </el-card>

    <el-alert v-if="detailForbidden" type="warning" :closable="false" show-icon :title="detailForbidden" data-test="ct-detail-forbidden" style="margin-bottom: 12px" />

    <el-card v-if="detail || detailError" v-loading="detailLoading" shadow="never" data-test="ct-detail-card" style="margin-bottom: 12px">
      <template #header>
        <div class="actions-row" style="justify-content: space-between">
          <strong>合同全景与状态带（API-03-048）</strong>
          <el-button size="small" text @click="clearDetail">关闭详情</el-button>
        </div>
      </template>
      <el-alert v-if="detailError" type="error" :closable="false" show-icon :title="detailError" data-test="ct-detail-error" />
      <template v-else-if="detail">
        <div class="b3-status-band">
          <div v-for="b in band" :key="b.key" class="b3-status-cell">
            <span class="muted" style="font-size: 12px">{{ b.label }}</span>
            <el-tag :type="b.tone" :data-test="`ct-band-${b.key}`">{{ b.value }}</el-tag>
          </div>
          <el-tag type="info" data-test="ct-band-version">row_version v{{ detail.row_version }}</el-tag>
        </div>

        <el-descriptions :column="3" size="small" border style="margin-bottom: 12px">
          <el-descriptions-item label="合同号"><span class="mono" data-test="ct-detail-no">{{ detail.contract_no }}</span></el-descriptions-item>
          <el-descriptions-item label="类型">{{ detail.kind }}</el-descriptions-item>
          <el-descriptions-item label="来源 source">{{ detail.source }}</el-descriptions-item>
          <el-descriptions-item label="标题" :span="2">
            <template v-if="!titleEditing">
              <span data-test="ct-detail-title">{{ detail.title }}</span>
              <el-button
                v-if="canUpdate()"
                size="small"
                link
                type="primary"
                style="margin-left: 8px"
                data-test="ct-title-edit"
                @click="startEditTitle"
              >
                修改标题
              </el-button>
            </template>
            <template v-else>
              <div class="actions-row">
                <el-input v-model="titleDraft" size="small" maxlength="200" data-test="ct-title-input" style="width: 320px" />
                <el-button size="small" type="primary" :loading="titleSaving" data-test="ct-title-save" @click="saveTitle">保存标题</el-button>
                <el-button size="small" @click="titleEditing = false">取消编辑</el-button>
              </div>
            </template>
          </el-descriptions-item>
          <el-descriptions-item label="签约主体"><span class="mono">{{ detail.entity_id }}</span></el-descriptions-item>
          <el-descriptions-item label="客户"><span class="mono">{{ detail.customer_id }}</span></el-descriptions-item>
          <el-descriptions-item label="关联关系 relation">{{ detail.relation || '—' }}</el-descriptions-item>
          <el-descriptions-item label="币种 currency">{{ detail.currency || 'CNY' }}</el-descriptions-item>
          <el-descriptions-item label="归属部门/负责人"><span class="mono" style="font-size: 11px">{{ String(detail.dept_id || '').slice(0, 8) }}… / {{ String(detail.owner_id || '').slice(0, 8) }}…</span></el-descriptions-item>
          <el-descriptions-item label="当前生效版次 active_revision">{{ detail.active_revision ?? '—' }}</el-descriptions-item>
          <el-descriptions-item label="签齐日 signed_on">{{ detail.signed_on || '—' }}</el-descriptions-item>
          <el-descriptions-item label="生效时间 effective_at">{{ textOrMasked(detail.effective_at) }}</el-descriptions-item>
          <el-descriptions-item label="终止时间 ended_at">{{ textOrMasked(detail.ended_at) }}</el-descriptions-item>
          <el-descriptions-item label="归档时间 archived_at">{{ detail.archived_at ? textOrMasked(detail.archived_at) : ARCHIVED_NOT_SET }}</el-descriptions-item>
          <el-descriptions-item label="更新时间">{{ detail.updated_at }}</el-descriptions-item>
        </el-descriptions>
        <div v-if="titleError" style="margin-bottom: 10px"><el-alert type="error" :closable="false" show-icon :title="titleError" data-test="ct-title-error" /></div>
        <el-alert v-if="anyMaskedAmount" type="info" :closable="false" show-icon style="margin-bottom: 10px" data-test="ct-masked-note" title="部分金额字段按服务端策略掩码（***）或隐藏（无查看权限），页面不补全明文、不以掩码值回填提交。" />

        <div class="actions-row" style="margin-bottom: 12px">
          <el-button size="small" plain data-test="ct-goto-versions" @click="goto('/contract/versions', str(detail, 'id'))">版本与标的</el-button>
          <el-button size="small" plain data-test="ct-goto-changes" @click="goto('/contract/changes', str(detail, 'id'))">补充协议与变更</el-button>
          <el-button size="small" plain data-test="ct-goto-signing" @click="goto('/contract/signing', str(detail, 'id'))">签署及生效核验</el-button>
          <el-button size="small" plain data-test="ct-goto-disclosures" @click="goto('/contract/disclosures', str(detail, 'id'))">客户资料开放</el-button>
        </div>

        <h3 class="b3-h3">人工动作（SM0302-1/2/3 与 SM0311-1；动作码与路由精确对应）</h3>
        <div class="b3-actions-wrap" data-test="ct-actions">
          <div v-for="opt in actions" :key="opt.act" class="b3-action-item">
            <el-button
              v-if="ctx.canDo(opt.ruleId)"
              size="small"
              :type="opt.danger ? 'danger' : 'primary'"
              plain
              :disabled="Boolean(opt.disabledReason)"
              :data-test="`ct-action-${opt.act}`"
              @click="openAction(detail, opt, 'contract')"
            >
              {{ opt.label }}
            </el-button>
            <span v-if="opt.disabledReason" class="b3-inline-reason" :data-test="`ct-reason-${opt.act}`">{{ opt.disabledReason }}</span>
            <span v-else-if="opt.needsApproval === 'required'" class="b3-inline-reason" :data-test="`ct-approval-hint-${opt.act}`">
              需已通过审批单（审批中心 B5）；无审批凭据时提交将被服务端 422 EVIDENCE 拒绝，不伪造通过。
            </span>
          </div>
          <span v-if="!actions.length" class="muted">当前状态无可用人工动作（终态或由系统/审批中心流转）。</span>
        </div>
        <div class="actions-row" style="margin-top: 8px">
          <el-button size="small" disabled data-test="ct-deferred-pdf">PDF 导出 / 打印（未开放，B6）</el-button>
          <el-button size="small" disabled data-test="ct-deferred-archive">归档动作（无归档 API，TBD-48）</el-button>
          <el-button size="small" disabled data-test="ct-deferred-copy">复制合同（无复制接口，TBD-55）</el-button>
        </div>
        <p class="muted" style="font-size: 12px; margin-top: 6px">
          已完成履约（completed）不等于已归档（TBD-48）；归档时间仅只读展示 archived_at。审批人通过/驳回、系统生效/替代无模块 03 路由（B5/系统，TBD-43/54）。
        </p>

        <el-alert
          v-if="firstPaymentGateInfo.applies && firstPaymentGateInfo.blocked"
          type="warning"
          :closable="false"
          show-icon
          :title="firstPaymentGateInfo.reason"
          style="margin-bottom: 8px"
          data-test="ct-first-payment-gate"
        />
        <h3 class="b3-h3">收款节点约定与触发事实（A4）</h3>
        <el-alert type="info" :closable="false" show-icon :title="A4_PAYMENT_NOTE" style="margin-bottom: 8px" data-test="ct-a4-note" />
        <el-table :data="facts" size="small" border data-test="ct-payment-facts">
          <el-table-column label="期次" width="70">
            <template #default="{ row }">{{ row.installment }}</template>
          </el-table-column>
          <el-table-column label="金额（含税）" min-width="130">
            <template #default="{ row }"><span class="mono">{{ row.amount }}</span></template>
          </el-table-column>
          <el-table-column prop="trigger" label="触发事件" min-width="100" />
          <el-table-column label="账期（天）" width="100">
            <template #default="{ row }">{{ row.termDays }}</template>
          </el-table-column>
          <el-table-column label="合同侧触发事实" min-width="280">
            <template #default="{ row }">
              <span :data-test="`ct-payment-fact-${row.installment}`">{{ row.fact }}</span>
            </template>
          </el-table-column>
        </el-table>
        <el-descriptions :column="2" size="small" border style="margin-top: 8px">
          <el-descriptions-item label="收款派生状态 SM0302-4"><span data-test="ct-derived-payment">{{ derivedStatusText('payment') }}</span></el-descriptions-item>
          <el-descriptions-item label="开票派生状态 SM0302-5"><span data-test="ct-derived-invoice">{{ derivedStatusText('invoice') }}</span></el-descriptions-item>
          <el-descriptions-item label="交付派生状态 SM0302-6"><span data-test="ct-derived-delivery">{{ derivedStatusText('delivery') }}</span></el-descriptions-item>
          <el-descriptions-item label="维保派生状态 SM0302-7"><span data-test="ct-derived-maintenance">{{ derivedStatusText('maintenance') }}</span></el-descriptions-item>
          <el-descriptions-item label="续费派生状态 SM0302-8"><span data-test="ct-derived-renewal">{{ derivedStatusText('renewal') }}</span></el-descriptions-item>
          <el-descriptions-item label="金额展示说明">{{ anyMaskedAmount ? '按服务端字段掩码策略展示 *** / —' : '金额来自版本只读字段，不使用浮点自算终值' }}</el-descriptions-item>
        </el-descriptions>

        <h3 class="b3-h3">版本列表（点击进入 UI-03-03）</h3>
        <el-table :data="versions" size="small" border data-test="ct-versions">
          <el-table-column prop="revision" label="版本号" width="80" />
          <el-table-column label="状态" width="130">
            <template #default="{ row }"><el-tag size="small" :type="b3Tone(row.state)">{{ versionLabel(row.state) }}</el-tag></template>
          </el-table-column>
          <el-table-column label="固定含税金额" min-width="140">
            <template #default="{ row }"><span class="mono">{{ moneyOrMasked(row.fixed_amount ?? undefined) }}</span></template>
          </el-table-column>
          <el-table-column prop="row_version" label="row_version" width="110" />
          <el-table-column prop="updated_at" label="更新时间" min-width="170" />
          <el-table-column label="操作" width="150">
            <template #default="{ row }">
              <el-button size="small" link type="primary" :data-test="`ct-ver-goto-${row.revision}`" @click="goto('/contract/versions', str(detail, 'id'))">去版本与标的</el-button>
            </template>
          </el-table-column>
        </el-table>

        <h3 class="b3-h3">报价占用（ct_quote_use，SM0305-1 只读）</h3>
        <el-table :data="quoteUses" size="small" border data-test="ct-quote-uses">
          <el-table-column label="报价行" min-width="180"><template #default="{ row }"><span class="mono">{{ row.quote_line_id }}</span></template></el-table-column>
          <el-table-column prop="state" label="占用状态" width="110" />
          <el-table-column label="金额" min-width="120"><template #default="{ row }"><span class="mono">{{ moneyOrMasked(row.amount) }}</span></template></el-table-column>
        </el-table>
        <p v-if="!quoteUses.length" class="muted" style="font-size: 12px">暂无报价占用（未选择报价行或未锁余量）。</p>

        <h3 class="b3-h3">履约待办（ct_delivery_job / SM0311-1）</h3>
        <el-table :data="jobs" size="small" border data-test="ct-jobs">
          <el-table-column label="动作 action" min-width="100">
            <template #default="{ row }">{{ row.action || '—' }}</template>
          </el-table-column>
          <el-table-column label="业务键 business_key" min-width="170">
            <template #default="{ row }"><span class="mono" style="font-size: 11px">{{ row.business_key || '—' }}</span></template>
          </el-table-column>
          <el-table-column label="状态" width="90">
            <template #default="{ row }"><el-tag size="small" :type="b3Tone(row.state)">{{ jobStateLabel(row.state) }}</el-tag></template>
          </el-table-column>
          <el-table-column label="执行人" min-width="110">
            <template #default="{ row }"><span class="mono" style="font-size: 11px">{{ row.owner_id ? String(row.owner_id).slice(0, 8) + '…' : '待领取' }}</span></template>
          </el-table-column>
          <el-table-column label="完成时间" min-width="160">
            <template #default="{ row }">{{ row.finished_at || '—' }}</template>
          </el-table-column>
          <el-table-column label="凭据" min-width="110">
            <template #default="{ row }"><span class="mono" style="font-size: 11px">{{ row.evidence_id ? String(row.evidence_id).slice(0, 8) + '…' : '—' }}</span></template>
          </el-table-column>
          <el-table-column label="操作" min-width="170">
            <template #default="{ row }">
              <template v-for="opt in jobActions(row, { meEmployeeId: session.me?.employee_id || '' })" :key="opt.act">
                <el-button
                  v-if="ctx.canDo(opt.ruleId)"
                  size="small"
                  :type="opt.danger ? 'danger' : 'primary'"
                  plain
                  :disabled="Boolean(opt.disabledReason)"
                  :data-test="`ct-job-${opt.act}-${row.id}`"
                  @click="openAction(row, opt, 'job')"
                >
                  {{ opt.label }}
                </el-button>
                <span v-if="opt.disabledReason" class="b3-inline-reason" :data-test="`ct-job-reason-${opt.act}-${row.id}`">{{ opt.disabledReason }}</span>
              </template>
            </template>
          </el-table-column>
        </el-table>
        <p v-if="!jobs.length" class="muted" style="font-size: 12px" data-test="ct-jobs-empty">暂无履约待办</p>
        <p class="muted" style="font-size: 12px">待办完成不代表项目验收通过、也不代表权益已开通/服务已起算（S2/B4）；待办状态 unknown/failed 由系统动作（SM0311-1-A04/A05/A06），不提供人工按钮。</p>

        <h3 class="b3-h3">协作人（ct_member，只读）</h3>
        <el-table :data="members" size="small" border data-test="ct-members">
          <el-table-column label="员工" min-width="180"><template #default="{ row }"><span class="mono">{{ row.employee_id }}</span></template></el-table-column>
          <el-table-column prop="role" label="角色" min-width="120" />
          <el-table-column prop="valid_from" label="生效自" min-width="160" />
          <el-table-column prop="valid_to" label="有效至" min-width="160" />
        </el-table>
        <p v-if="!members.length" class="muted" style="font-size: 12px">暂无协作人</p>
        <el-button size="small" disabled data-test="ct-member-edit-disabled">维护协作人（无写接口，B3-D-11 / TBD-55 未开放）</el-button>

        <h3 class="b3-h3">生效依据（ct_effect_basis）与状态凭据（ct_event）</h3>
        <el-table :data="basisList" size="small" border data-test="ct-basis">
          <el-table-column prop="condition_key" label="条件编号" min-width="130" />
          <el-table-column label="金额" min-width="110"><template #default="{ row }"><span class="mono">{{ moneyOrMasked(row.amount) }}</span></template></el-table-column>
          <el-table-column prop="checked_at" label="核验时间" min-width="160" />
          <el-table-column prop="evidence_id" label="证明材料" min-width="160" />
        </el-table>
        <p v-if="!basisList.length" class="muted" style="font-size: 12px">暂无生效依据</p>

        <el-table :data="events" size="small" border data-test="ct-events" style="margin-top: 8px">
          <el-table-column label="事件键" min-width="180"><template #default="{ row }"><span class="mono" style="font-size: 11px">{{ row.event_key }}</span></template></el-table-column>
          <el-table-column prop="kind" label="类型" min-width="110" />
          <el-table-column label="迁移" min-width="150"><template #default="{ row }">{{ row.from_state || '—' }} → {{ row.to_state || '—' }}</template></el-table-column>
          <el-table-column prop="dimension" label="维度" width="90" />
          <el-table-column prop="occurred_at" label="发生时间" min-width="160" />
        </el-table>
        <p v-if="!events.length" class="muted" style="font-size: 12px">暂无状态凭据</p>
        <el-alert type="info" :closable="false" show-icon :title="TBD_40_CONFIRM_NOTE" style="margin-top: 8px" data-test="ct-tbd40-note" />
      </template>
    </el-card>

    <el-card shadow="never">
      <template #header><strong>顺延与禁用能力说明（不冒充已实现）</strong></template>
      <div class="b3-deferred-list">
        <div v-for="f in DEFERRED_FEATURES" :key="f.key" class="b3-deferred-item">
          <el-button size="small" disabled :data-test="`ct-deferred-${f.key}`">{{ f.label }}（未开放）</el-button>
          <span class="muted">{{ f.reason }}</span>
        </div>
      </div>
    </el-card>

    <el-dialog v-model="createVisible" title="起草合同（API-03-002）" width="680px" style="max-width: calc(100vw - 32px)">
      <el-alert v-if="formError" type="error" :closable="false" show-icon :title="formError" style="margin-bottom: 12px" data-test="ct-form-error" />
      <el-form label-position="top">
        <div class="b3-grid-2">
          <el-form-item label="本方签约主体 entity_id（必填）" required>
            <el-input v-model="form.entityId" class="mono" data-test="ct-entity" />
          </el-form-item>
          <el-form-item label="客户 customer_id（必填）" required>
            <el-input v-model="form.customerId" class="mono" data-test="ct-customer" />
          </el-form-item>
          <el-form-item label="标题 title（≤200）" required>
            <el-input v-model="form.title" maxlength="200" data-test="ct-title" />
          </el-form-item>
          <el-form-item label="合同类型 kind（≤32）" required>
            <el-input v-model="form.kind" maxlength="32" data-test="ct-kind" />
          </el-form-item>
          <el-form-item label="起草来源 source（≤48）" required>
            <el-input v-model="form.source" maxlength="48" data-test="ct-source" />
          </el-form-item>
          <el-form-item label="关联商机 opportunity_id（可选，须与客户一致）">
            <el-input v-model="form.opportunityId" class="mono" data-test="ct-opp" />
          </el-form-item>
          <el-form-item label="续签原合同 parent_id（续签来源必填）">
            <el-input v-model="form.parentId" class="mono" data-test="ct-parent" />
          </el-form-item>
          <el-form-item label="合同模板 template_id（可选，须启用且同主体）">
            <el-input v-model="form.templateId" class="mono" data-test="ct-template" />
          </el-form-item>
        </div>
        <p class="muted" style="font-size: 12px">
          起草不触发成交/赢单、不生成应收（仅首次合同生效触发一次赢单）；商机与客户不一致返回 409 03_002_PARTY；报价转合同仅带商机/客户上下文（报价行在 UI-03-03 手工选择，TBD-51）。
        </p>
      </el-form>
      <template #footer>
        <el-button :disabled="saving" @click="createVisible = false">取消编辑</el-button>
        <el-button type="primary" :loading="saving" data-test="ct-submit" @click="submitCreate">起草合同</el-button>
      </template>
    </el-dialog>

    <B3ActionDialog
      v-if="actionDialog.option"
      v-model="actionDialog.visible"
      :title="`${actionDialog.option.label}${actionDialog.kind === 'job' ? '（履约待办）' : '（合同主档）'}`"
      :action-label="actionDialog.option.label"
      :target-summary="actionDialog.row ? (actionDialog.kind === 'job' ? `待办 ${str(actionDialog.row, 'action')} · ${str(actionDialog.row, 'business_key')}` : `合同 ${str(detail, 'contract_no')} · ${str(detail, 'title')}`) : ''"
      :impact-text="actionDialog.option.danger ? '危险动作：将变更对象状态并写入状态历史与审计；提交前请核对依据。' : '将按当前状态执行精确动作码；成功后以服务端回读为准。'"
      :danger="actionDialog.option.danger"
      :reason-default="actionDialog.option.reasonDefault"
      :needs-evidence="Boolean(actionDialog.option.needsEvidence)"
      :evidence-hint="actionDialog.option.evidenceHint || ''"
      :needs-evidence-or-conclusion="Boolean(actionDialog.option.needsEvidenceOrConclusion)"
      :needs-approval="actionDialog.option.needsApproval || 'none'"
      :approval-hint="actionDialog.option.approvalHint || ''"
      :needs-until="Boolean(actionDialog.option.needsUntil)"
      :needs-conclusion="Boolean(actionDialog.option.needsConclusion)"
      :submit="submitAction"
    />
  </div>
</template>
