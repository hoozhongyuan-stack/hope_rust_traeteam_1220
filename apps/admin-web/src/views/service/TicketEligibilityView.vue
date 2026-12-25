<script setup lang="ts">
// UI-05-05 服务资格与商务确认：权益快照/实时核权（covered/disputed/excluded，409 05_006_RIGHT_SCOPE 如实提示）、
// 额外服务收费发起与送审/拒绝/核清（状态裁剪、If-Match 取 svc_ticket / svc_charge 的 row_version、412 双栏、428 刷新）
import { computed, onMounted, reactive, ref } from 'vue'
import { useRoute } from 'vue-router'
import type { Row } from '@/lib/b2Types'
import PageHeader from '@/components/PageHeader.vue'
import TicketFeedback from '@/components/ticket/TicketFeedback.vue'
import { createTicketContext, provideTicketContext } from '@/composables/ticketContext'
import { useTicketLookups } from '@/composables/ticketLookups'
import {
  listSvc,
  getSvc,
  getSvcDetails,
  verifyTicketScope,
  createCharge,
  postChargeAction,
} from '@/lib/apiTicket'
import {
  formatBeijing,
  validateScopeInput,
  validateChargeCreateInput,
  validateActionReasonInput,
  scopeResultLabel,
  chargeStatusLabel,
  availableChargeActions,
  ticketStatusLabel,
} from '@/lib/ticketLogic'
import { useSessionStore } from '@/stores/session'

const session = useSessionStore()
const ctx = provideTicketContext(createTicketContext())

function chargeActionsFor(row: Row) {
  return availableChargeActions(session.me, String(row.status), ctx.deniedRules)
}
const lookups = useTicketLookups()
const route = useRoute()

const canScope = computed(() => ctx.canRead('API-05-046'))
const canCharge = computed(() => ctx.canRead('API-05-057'))

const activeTab = ref<'scope' | 'charge'>(canScope.value ? 'scope' : 'charge')
const ticketId = ref(String(route.query.ticketId || ''))
const ticketOptions = ref<Row[]>([])
const ticket = ref<Row | null>(null)
const ticketLoading = ref(false)
const ticketError = ref('')

const scopeRows = ref<Row[]>([])
const scopeLoading = ref(false)
const scopeForm = reactive({ contract_id: '', right_id: '', asset_id: '', env_id: '', reason: '' })
const scopeErrors = ref<string[]>([])
const lastScopeResult = ref<Row | null>(null)
const insufficient = ref(false)

const chargeRows = ref<Row[]>([])
const chargeLoading = ref(false)
const chargeForm = reactive({ scope: '', amount: '', line_id: '', opportunity_id: '' })
const chargeErrors = ref<string[]>([])

const chargeActionDialog = ref(false)
const chargeActionTarget = ref<{ row: Row; action: { code: 'sm0517-1-a01' | 'sm0517-1-a04' | 'sm0517-1-a05'; ruleId: string; label: string } } | null>(null)
const chargeActionForm = reactive({ reason: '', approval_id: '' })
const chargeActionErrors = ref<string[]>([])

const latestScopeResult = computed(() => {
  if (!scopeRows.value.length) return ''
  const sorted = [...scopeRows.value].sort((a, b) => Number(b.revision || 0) - Number(a.revision || 0))
  return String(sorted[0].result || '')
})

const canSubmitCharge = computed(() => ctx.canDo('ticket.chargeCreate') && latestScopeResult.value !== 'disputed')

async function loadTicketOptions() {
  if (!ctx.canRead('API-05-045')) return
  try {
    ticketOptions.value = (await listSvc('svc-ticket', { limit: 50 })).items
  } catch {
    ticketOptions.value = []
  }
}

async function selectTicket(id: string) {
  ticketId.value = id.trim()
  insufficient.value = false
  lastScopeResult.value = null
  ctx.clearFeedback()
  if (!ticketId.value) {
    ticket.value = null
    scopeRows.value = []
    chargeRows.value = []
    return
  }
  ticketLoading.value = true
  ticketError.value = ''
  try {
    if (ctx.canRead('API-05-064')) {
      ticket.value = await getSvc('svc-ticket', ticketId.value)
    } else {
      ticketError.value = '缺少工单详情权限 API-05-064，无法读取工单最新 row_version；为避免伪造版本已停用核权/收费写入。'
      ticket.value = null
    }
  } catch (err) {
    ticketError.value = err instanceof Error ? err.message : '工单不可见'
    ticket.value = null
  } finally {
    ticketLoading.value = false
  }
  await Promise.all([loadScopes(), loadCharges()])
}

async function loadScopes() {
  if (!canScope.value || !ticketId.value) return
  scopeLoading.value = true
  try {
    const page = await listSvc('svc-scope', { ticket_id: ticketId.value, limit: 20 })
    const { byId } = await getSvcDetails('svc-scope', page.items.map((r) => String(r.id)), 4)
    scopeRows.value = page.items
      .map((r) => ({ ...r, ...(byId[String(r.id)] || {}) }))
      .sort((a, b) => Number(b.revision || 0) - Number(a.revision || 0))
  } finally {
    scopeLoading.value = false
  }
}

async function loadCharges() {
  if (!canCharge.value || !ticketId.value) return
  chargeLoading.value = true
  try {
    const page = await listSvc('svc-charge', { ticket_id: ticketId.value, limit: 50 })
    const { byId } = await getSvcDetails('svc-charge', page.items.map((r) => String(r.id)), 4)
    chargeRows.value = page.items.map((r) => ({ ...r, ...(byId[String(r.id)] || {}) }))
  } finally {
    chargeLoading.value = false
  }
}

async function submitScope() {
  if (!ticket.value) return
  const v = validateScopeInput(scopeForm)
  scopeErrors.value = v.errors
  insufficient.value = false
  if (!v.ok) return
  lastScopeResult.value = null
  const res = await ctx.runWrite({
    ruleId: 'ticket.verifyScope',
    label: '核实工单权益',
    row: ticket.value,
    localCompare: { status: ticket.value.status },
    labels: { status: '工单状态', row_version: '工单版本 row_version' },
    refetch: async () => {
      const fresh = await getSvc('svc-ticket', ticketId.value)
      ticket.value = fresh
      return fresh
    },
    send: (version) => verifyTicketScope(ticketId.value, v.body, version),
    onSuccess: async (r) => {
      lastScopeResult.value = r
      await Promise.all([loadScopes(), refreshTicketOnly()])
    },
  })
  if (!res && ctx.lastError.value?.kind === 'insufficient-rights') {
    insufficient.value = true
  }
}

async function refreshTicketOnly() {
  if (ticketId.value && ctx.canRead('API-05-064')) {
    try {
      ticket.value = await getSvc('svc-ticket', ticketId.value)
    } catch {
      // 保留旧快照，下次操作由服务端 If-Match 校验
    }
  }
}

async function submitCharge() {
  if (!ticket.value) return
  const v = validateChargeCreateInput(chargeForm)
  chargeErrors.value = v.errors
  if (!v.ok) return
  if (latestScopeResult.value === 'disputed') {
    chargeErrors.value = ['当前权益处于争议状态（disputed），不可直接收费；请先完成商务/权益核实。']
    return
  }
  const res = await ctx.runWrite({
    ruleId: 'ticket.chargeCreate',
    label: '发起额外服务收费确认',
    row: ticket.value,
    localCompare: { status: ticket.value.status },
    labels: { status: '工单状态' },
    refetch: async () => {
      const fresh = await getSvc('svc-ticket', ticketId.value)
      ticket.value = fresh
      return fresh
    },
    send: (version) => createCharge(ticketId.value, v.body, version),
    successText: '收费确认单已创建（draft 草稿），请核对后送审；报价须由客户确认金额与版本一致后方为已确认',
    onSuccess: async () => {
      chargeForm.scope = ''
      chargeForm.amount = ''
      await Promise.all([loadCharges(), refreshTicketOnly()])
    },
  })
  void res
}

function openChargeAction(row: Row, action: { code: 'sm0517-1-a01' | 'sm0517-1-a04' | 'sm0517-1-a05'; ruleId: string; label: string }) {
  chargeActionTarget.value = { row: { ...row }, action }
  chargeActionForm.reason = action.code === 'sm0517-1-a01' ? '报价核对无误，提交商务送审' : action.code === 'sm0517-1-a04' ? '商务款项与审批依据已核对核清' : ''
  chargeActionForm.approval_id = ''
  chargeActionErrors.value = []
  chargeActionDialog.value = true
}

async function submitChargeAction() {
  const target = chargeActionTarget.value
  if (!target) return
  const rErr = validateActionReasonInput(chargeActionForm.reason)
  const errors = [...rErr.errors]
  if (chargeActionForm.approval_id.trim()) {
    if (!/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(chargeActionForm.approval_id.trim())) {
      errors.push('approval_id 须为有效 UUID')
    }
  }
  chargeActionErrors.value = errors
  if (errors.length) return
  await ctx.runWrite({
    ruleId: target.action.ruleId,
    label: target.action.label,
    row: target.row,
    localCompare: { status: target.row.status },
    labels: { status: '商务确认状态', amount: '报价金额' },
    refetch: async () => {
      const fresh = await getSvc('svc-charge', String(target.row.id))
      chargeRows.value = chargeRows.value.map((r) => (r.id === fresh.id ? { ...r, ...fresh } : r))
      return fresh
    },
    send: (version) =>
      postChargeAction(
        String(target.row.id),
        target.action.code,
        {
          reason: chargeActionForm.reason.trim(),
          ...(chargeActionForm.approval_id.trim() ? { approval_id: chargeActionForm.approval_id.trim() } : {}),
        },
        version,
      ),
    onSuccess: async () => {
      chargeActionDialog.value = false
      await Promise.all([loadCharges(), refreshTicketOnly()])
    },
  })
}

onMounted(async () => {
  void lookups.loadAll()
  await loadTicketOptions()
  if (ticketId.value) await selectTicket(ticketId.value)
})
</script>

<template>
  <div class="page-wrap" data-test="ticket-eligibility-page" data-ui-code="UI-05-05">
    <PageHeader
      title="服务资格与商务确认"
      ui-code="UI-05-05"
      description="提交时权益快照与受理时余额核对；优先合同指定项；争议允许初诊但核清商务条件前不执行收费工作；余额不足 409 如实提示不伪造成功"
      extra-meta="API-05-006/017/038/039/040/046/057"
    />

    <TicketFeedback />

    <el-card shadow="never" style="margin-bottom: 12px">
      <div class="query-bar" style="display: flex; gap: 10px; align-items: center; flex-wrap: wrap">
        <el-select
          v-if="ticketOptions.length"
          :model-value="ticketId"
          filterable
          clearable
          placeholder="选择工单（显示单号与标题）"
          style="width: 420px"
          data-test="elig-ticket-select"
          @change="(v: unknown) => selectTicket(String(v || ''))"
        >
          <el-option v-for="t in ticketOptions" :key="String(t.id)" :label="`${t.ticket_no} · ${t.title}`" :value="String(t.id)" />
        </el-select>
        <el-input v-model="ticketId" placeholder="或直接输入工单 UUID 后回车加载" style="width: 380px" data-test="elig-ticket-input" @keyup.enter="selectTicket(ticketId)" />
        <el-button type="primary" :loading="ticketLoading" data-test="elig-load-btn" @click="selectTicket(ticketId)">加载工单权益与商务</el-button>
      </div>
      <el-alert v-if="ticketError" type="error" :closable="false" show-icon style="margin-top: 10px" :title="ticketError" data-test="elig-ticket-error" />
      <div v-if="ticket" style="margin-top: 12px" data-test="elig-ticket-summary">
        <el-descriptions :column="3" size="small" border>
          <el-descriptions-item label="单号">{{ ticket.ticket_no || '—' }}</el-descriptions-item>
          <el-descriptions-item label="状态">{{ ticketStatusLabel(String(ticket.status)) }}</el-descriptions-item>
          <el-descriptions-item label="工单 row_version"><span class="mono" data-test="elig-ticket-rv">v{{ ticket.row_version }}</span></el-descriptions-item>
          <el-descriptions-item label="标题" :span="2">{{ ticket.title || '—' }}</el-descriptions-item>
          <el-descriptions-item label="客户">{{ lookups.customerLabel(ticket.customer_id) }}</el-descriptions-item>
        </el-descriptions>
      </div>
    </el-card>

    <el-tabs v-model="activeTab" data-test="elig-tabs">
      <el-tab-pane v-if="canScope" label="服务权益核实与快照" name="scope">
        <div v-if="insufficient" class="panel" style="padding: 14px; margin-bottom: 12px; border: 1px solid #f56c6c" data-test="scope-insufficient-card">
          <el-alert type="error" :closable="false" show-icon>
            <template #title><strong>权益余额不足（409 05_006_RIGHT_SCOPE）——未扣次、不伪造成功</strong></template>
            <div data-test="scope-insufficient-text">{{ ctx.lastError.value?.detail || '可用权益余额不足，本次核权已被服务端拒绝，未产生 covered 扣减记录。' }}</div>
          </el-alert>
          <div style="margin-top: 10px; display: flex; gap: 10px; flex-wrap: wrap">
            <el-button size="small" data-test="insufficient-retry-scope" @click="loadScopes">重新查询权益判定记录</el-button>
            <el-button v-if="canCharge" size="small" type="warning" data-test="insufficient-go-charge" @click="activeTab = 'charge'; insufficient = false">转商务确认：发起额外服务收费</el-button>
          </div>
        </div>

        <el-row :gutter="12">
          <el-col :xs="24" :lg="11">
            <el-card shadow="never">
              <template #header><strong>核权表单（If-Match 取工单 row_version）</strong></template>
              <el-form label-position="top">
                <el-form-item label="合同 contract_id">
                  <el-select
                    v-if="lookups.contractsOf(String(ticket?.customer_id || '')).length"
                    v-model="scopeForm.contract_id"
                    filterable
                    allow-create
                    clearable
                    style="width: 100%"
                    data-test="scope-contract-select"
                    placeholder="优先合同指定项；留空由服务端按条件匹配最早到期项"
                  >
                    <el-option v-for="c in lookups.contractsOf(String(ticket?.customer_id || ''))" :key="String(c.id)" :label="`${c.contract_no || ''} ${c.title || ''}`" :value="String(c.id)" />
                  </el-select>
                  <el-input v-else v-model="scopeForm.contract_id" placeholder="合同 UUID（可选，留空由服务端匹配）" data-test="scope-contract-input" />
                </el-form-item>
                <el-form-item label="权益/合同行 right_id">
                  <el-input v-model="scopeForm.right_id" placeholder="合同行/权益 ID（可选 UUID）" data-test="scope-right-input" />
                </el-form-item>
                <el-row :gutter="10">
                  <el-col :span="12">
                    <el-form-item label="资产 asset_id">
                      <el-input v-model="scopeForm.asset_id" placeholder="可选 UUID" data-test="scope-asset-input" />
                    </el-form-item>
                  </el-col>
                  <el-col :span="12">
                    <el-form-item label="环境 env_id">
                      <el-input v-model="scopeForm.env_id" placeholder="可选 UUID" data-test="scope-env-input" />
                    </el-form-item>
                  </el-col>
                </el-row>
                <el-form-item label="核权依据说明 reason" required>
                  <el-input v-model="scopeForm.reason" type="textarea" :rows="2" maxlength="500" placeholder="例如：合同内年度维保次数核权" data-test="scope-reason-input" />
                </el-form-item>
              </el-form>
              <el-alert v-if="scopeErrors.length" type="error" :closable="false" style="margin-bottom: 10px" data-test="scope-local-errors">
                <div v-for="(e, i) in scopeErrors" :key="i">· {{ e }}</div>
              </el-alert>
              <el-button
                type="primary"
                :disabled="!ticket || !ctx.canDo('ticket.verifyScope')"
                :loading="ctx.busy.value"
                data-test="scope-submit-btn"
                @click="submitScope"
              >核实工单权益</el-button>
              <div v-if="!ctx.canDo('ticket.verifyScope')" class="muted" style="font-size: 12px; margin-top: 6px" data-test="scope-denied-reason">
                {{ ctx.decisionOf('ticket.verifyScope').reason }}
              </div>

              <div v-if="lastScopeResult" class="scope-result-box" style="margin-top: 14px" :data-result="String(lastScopeResult.result || '')" data-test="scope-result">
                <el-alert
                  :type="lastScopeResult.result === 'covered' ? 'success' : lastScopeResult.result === 'disputed' ? 'warning' : 'info'"
                  :closable="false"
                  show-icon
                >
                  <template #title>核权结果：{{ scopeResultLabel(String(lastScopeResult.result)) }}</template>
                  <div data-test="scope-result-available">本次判定后可用余额（available）：<b>{{ lastScopeResult.available ?? '0' }}</b></div>
                  <div v-if="lastScopeResult.result === 'disputed'" style="font-size: 12px; margin-top: 4px">
                    争议不自动通过、不扣次；可继续做初步诊断，但须核清商务条件后才执行收费工作，且争议状态不可直接发起收费。
                  </div>
                  <div v-else-if="lastScopeResult.result === 'excluded'" style="font-size: 12px; margin-top: 4px">
                    合同期限或服务范围外，不扣减权益次数；可另行发起额外服务收费。
                  </div>
                </el-alert>
              </div>
            </el-card>
          </el-col>

          <el-col :xs="24" :lg="13">
            <el-card shadow="never" v-loading="scopeLoading">
              <template #header><strong>权益判定快照（API-05-046 / 065，revision 倒序）</strong></template>
              <el-table :data="scopeRows" size="small" data-test="scope-history-table">
                <el-table-column prop="revision" label="版本" width="70" />
                <el-table-column label="结果" min-width="150">
                  <template #default="{ row }">
                    <el-tag :type="row.result === 'covered' ? 'success' : row.result === 'disputed' ? 'warning' : 'info'" size="small" :data-test="`scope-row-result-${row.revision}`">
                      {{ scopeResultLabel(String(row.result)) }}
                    </el-tag>
                  </template>
                </el-table-column>
                <el-table-column label="合同 ID" min-width="120" show-overflow-tooltip>
                  <template #default="{ row }">{{ row.contract_id || '—' }}</template>
                </el-table-column>
                <el-table-column label="权益项 right_id" min-width="120" show-overflow-tooltip>
                  <template #default="{ row }">{{ row.right_id || '—' }}</template>
                </el-table-column>
                <el-table-column label="判定时间（北京）" width="175">
                  <template #default="{ row }">{{ formatBeijing(row.created_at || row.updated_at) }}</template>
                </el-table-column>
              </el-table>
              <p v-if="!scopeRows.length && !scopeLoading" class="muted" data-test="scope-empty">尚无权益判定记录，提交核权后生成 revision 快照。</p>
            </el-card>
          </el-col>
        </el-row>
      </el-tab-pane>

      <el-tab-pane v-if="canCharge" label="商务确认与收费明细" name="charge">
        <el-row :gutter="12">
          <el-col :xs="24" :lg="10">
            <el-card shadow="never">
              <template #header><strong>发起额外服务收费（API-05-017）</strong></template>
              <el-alert
                v-if="latestScopeResult === 'disputed'"
                type="warning"
                :closable="false"
                show-icon
                title="当前最新权益为争议（disputed）：争议未核清不可直接收费，提交按钮已停用。"
                style="margin-bottom: 10px"
                data-test="charge-disputed-block"
              />
              <el-form label-position="top">
                <el-form-item label="收费范围说明 scope" required>
                  <el-input v-model="chargeForm.scope" maxlength="200" placeholder="例如：合同外现场巡检 1 次" data-test="charge-scope-input" />
                </el-form-item>
                <el-form-item label="报价金额 amount（元，最多两位小数）" required>
                  <el-input v-model="chargeForm.amount" placeholder="例如 800.00" data-test="charge-amount-input" />
                </el-form-item>
                <el-form-item label="合同行 line_id（可选）">
                  <el-input v-model="chargeForm.line_id" placeholder="关联合同标的行 UUID（报价金额须与报价版本一致）" data-test="charge-line-input" />
                </el-form-item>
                <el-form-item label="商机 opportunity_id（可选）">
                  <el-input v-model="chargeForm.opportunity_id" placeholder="关联商机 UUID" data-test="charge-opp-input" />
                </el-form-item>
              </el-form>
              <el-alert v-if="chargeErrors.length" type="error" :closable="false" style="margin-bottom: 10px" data-test="charge-local-errors">
                <div v-for="(e, i) in chargeErrors" :key="i">· {{ e }}</div>
              </el-alert>
              <el-button
                type="primary"
                :disabled="!ticket || !canSubmitCharge"
                :loading="ctx.busy.value"
                data-test="charge-submit-btn"
                @click="submitCharge"
              >创建收费确认单</el-button>
              <div v-if="!ctx.canDo('ticket.chargeCreate')" class="muted" style="font-size: 12px; margin-top: 6px">{{ ctx.decisionOf('ticket.chargeCreate').reason }}</div>
            </el-card>
          </el-col>

          <el-col :xs="24" :lg="14">
            <el-card shadow="never" v-loading="chargeLoading">
              <template #header><strong>工单商务确认明细（API-05-057 / 076）</strong></template>
              <el-table :data="chargeRows" size="small" data-test="charge-list-table">
                <el-table-column label="金额" width="110">
                  <template #default="{ row }">¥ {{ row.amount }}</template>
                </el-table-column>
                <el-table-column label="状态" width="140">
                  <template #default="{ row }">
                    <el-tag size="small" :type="row.status === 'cleared' || row.status === 'accepted' ? 'success' : row.status === 'declined' ? 'danger' : 'warning'">
                      {{ chargeStatusLabel(String(row.status)) }}
                    </el-tag>
                  </template>
                </el-table-column>
                <el-table-column prop="revision" label="版本" width="70" />
                <el-table-column label="row_version" width="100">
                  <template #default="{ row }">v{{ row.row_version }}</template>
                </el-table-column>
                <el-table-column label="操作" min-width="220">
                  <template #default="{ row }">
                    <template v-for="a in chargeActionsFor(row)" :key="a.code">
                      <el-button size="small" :data-test="`charge-act-${a.code}-${row.id}`" @click="openChargeAction(row, a)">{{ a.label }}</el-button>
                    </template>
                    <span v-if="!chargeActionsFor(row).length" class="muted" style="font-size: 12px">无可用商务动作</span>
                  </template>
                </el-table-column>
              </el-table>
              <p v-if="!chargeRows.length && !chargeLoading" class="muted" data-test="charge-empty">暂无商务收费记录。</p>
            </el-card>
          </el-col>
        </el-row>
      </el-tab-pane>
    </el-tabs>

    <el-dialog v-model="chargeActionDialog" :title="chargeActionTarget?.action.label || '商务确认动作'" width="480px" append-to-body data-test="charge-action-dialog">
      <el-form label-position="top">
        <el-form-item label="办理原因 reason" required>
          <el-input v-model="chargeActionForm.reason" type="textarea" :rows="3" maxlength="500" data-test="charge-action-reason" />
        </el-form-item>
        <el-form-item v-if="chargeActionTarget?.action.code === 'sm0517-1-a01'" label="关联审批单 approval_id（可选，已审批通过则直达 offered 报价）">
          <el-input v-model="chargeActionForm.approval_id" placeholder="审批单 UUID" data-test="charge-action-approval" />
        </el-form-item>
      </el-form>
      <el-alert v-if="chargeActionErrors.length" type="error" :closable="false" style="margin-bottom: 10px">
        <div v-for="(e, i) in chargeActionErrors" :key="i">· {{ e }}</div>
      </el-alert>
      <template #footer>
        <el-button @click="chargeActionDialog = false">取消</el-button>
        <el-button type="primary" :loading="ctx.busy.value" data-test="charge-action-confirm" @click="submitChargeAction">确认提交</el-button>
      </template>
    </el-dialog>
  </div>
</template>
