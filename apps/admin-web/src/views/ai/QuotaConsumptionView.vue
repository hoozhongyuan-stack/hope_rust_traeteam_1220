<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { useRouter } from 'vue-router'
import { ElMessage } from 'element-plus'
import { useSessionStore } from '@/stores/session'
import { QUOTA_SCOPE_HINTS, QUOTA_UNITS, stateLabel } from '@/lib/aiCatalog'
import {
  computeBudgetMetrics, firstError, formatAiDateTime, modelFeeView, shortId, validateQuotaCreate, type FieldErrors,
} from '@/lib/aiRules'
import {
  createAiQuota, getAiCall, getAiQuota, getAiQuotaHold, getQuotaWarnings, listAiCalls, listAiQuotaHolds, listAiQuotas, type AiRow,
} from '@/lib/apiAi'
import AiErrorAlert from '@/components/ai/AiErrorAlert.vue'
import { useAiCursorList } from '@/composables/useAiCursorList'

const router = useRouter()
const session = useSessionStore()
const can = (perm: string) => session.can(perm)

// ---------------- 额度预算卡（064 / 082） ----------------
const quotas = useAiCursorList(async (q) => listAiQuotas(q))
const scopeKeyword = ref('')
const warnOnly = ref(false)
const activeQuotaTab = ref('budgets')

const budgetCards = computed(() => quotas.items.value
  .map((q) => ({ row: q, budget: computeBudgetMetrics({ cap: q.cap, used: q.used, reserved: q.reserved, warnRatio: q.warn_ratio }) }))
  .filter((c) => c.budget !== null)
  .filter((c) => {
    if (scopeKeyword.value.trim() && !String(c.row.scope_key).toLowerCase().includes(scopeKeyword.value.trim().toLowerCase())) return false
    if (warnOnly.value && c.budget!.level === 'normal') return false
    return true
  }))

async function reloadQuotas() {
  if (!can('api.12.064')) return
  await quotas.loadFirst({ limit: 100 })
  await loadWarnings()
}

// 额度预警接口 quota-warnings：后端当前授权 api.12.088（与页面主权限 api.12.064 不同，做非阻断降级提示）
const warningsLoading = ref(false)
const warningsError = ref<unknown | null>(null)
const warningsData = ref<AiRow | null>(null)
const warningsSkippedNote = ref('')

async function loadWarnings() {
  warningsError.value = null
  warningsData.value = null
  warningsSkippedNote.value = ''
  if (!can('api.12.088')) {
    warningsSkippedNote.value = '额度预警补充接口 /ai/quota-warnings 在后端-s3 要求 api.12.088 权限点，当前账号未授予；下方预算卡仍按 064 已授权数据精确计算已用/上限与预警线。'
    return
  }
  warningsLoading.value = true
  try {
    warningsData.value = await getQuotaWarnings()
  } catch (e) {
    warningsError.value = e
  } finally {
    warningsLoading.value = false
  }
}

const quotaDetailOpen = ref(false)
const quotaDetailRow = ref<AiRow | null>(null)
const quotaDetailError = ref<unknown | null>(null)
async function openQuotaDetail(row: AiRow) {
  quotaDetailOpen.value = true
  quotaDetailRow.value = null
  quotaDetailError.value = null
  try {
    quotaDetailRow.value = (await getAiQuota(String(row.id))).row
  } catch (e) {
    quotaDetailError.value = e
  }
}

// ---------------- 新建额度（006） ----------------
const quotaDialog = ref(false)
const quotaBusy = ref(false)
const quotaError = ref<unknown | null>(null)
const quotaErrors = ref<FieldErrors>({})
const makeDates = () => ({
  s: new Date(Date.now() - 60 * 60 * 1000).toISOString(),
  e: new Date(Date.now() + 24 * 60 * 60 * 1000).toISOString(),
})
const initD = makeDates()
const quotaForm = reactive({
  scope_key: '', unit: 'count', cap: '10', warn_ratio: '0.8', starts_at: initD.s, ends_at: initD.e,
})

function openQuotaDialog() {
  quotaError.value = null
  quotaErrors.value = {}
  const d = makeDates()
  quotaForm.starts_at = d.s
  quotaForm.ends_at = d.e
  quotaDialog.value = true
}

async function submitQuota() {
  quotaError.value = null
  quotaErrors.value = {}
  const { body, errors } = validateQuotaCreate({ ...quotaForm }, new Date().toISOString())
  if (Object.keys(errors).length) {
    quotaErrors.value = errors
    quotaError.value = { status: 0, code: 'LOCAL_VALIDATION', message: firstError(errors) }
    return
  }
  quotaBusy.value = true
  try {
    const res = await createAiQuota(body)
    ElMessage.success(`额度已创建（quota_id：${shortId(res.data.quota_id ?? res.data.id)}）`)
    quotaDialog.value = false
    quotaForm.scope_key = ''
    if (can('api.12.064')) await reloadQuotas()
  } catch (e) {
    quotaError.value = e
  } finally {
    quotaBusy.value = false
  }
}

// ---------------- 预占台账（065 / 083） ----------------
const holdQuotaFilter = ref('')
const holds = useAiCursorList(async (q) => listAiQuotaHolds(q))
const filteredHolds = computed(() => holds.items.value.filter((h) => {
  if (holdQuotaFilter.value && String(h.quota_id) !== holdQuotaFilter.value) return false
  return true
}))

async function reloadHolds() {
  if (!can('api.12.065')) return
  await holds.loadFirst(holdQuotaFilter.value ? { quota_id: holdQuotaFilter.value, limit: 50 } : { limit: 50 })
}

const holdDetailOpen = ref(false)
const holdDetailRow = ref<AiRow | null>(null)
const holdDetailError = ref<unknown | null>(null)
async function openHoldDetail(row: AiRow) {
  holdDetailOpen.value = true
  holdDetailRow.value = null
  holdDetailError.value = null
  try {
    holdDetailRow.value = (await getAiQuotaHold(String(row.id))).row
  } catch (e) {
    holdDetailError.value = e
  }
}

// ---------------- 模型调用明细（060 / 078） ----------------
const callFilters = reactive({ state: '' })
const calls = useAiCursorList(async (q) => listAiCalls(q))
async function reloadCalls() {
  if (!can('api.12.060')) return
  await calls.loadFirst(callFilters.state ? { state: callFilters.state, limit: 50 } : { limit: 50 })
}

const callDetailOpen = ref(false)
const callDetailRow = ref<AiRow | null>(null)
const callDetailError = ref<unknown | null>(null)
async function openCallDetail(row: AiRow) {
  callDetailOpen.value = true
  callDetailRow.value = null
  callDetailError.value = null
  try {
    callDetailRow.value = (await getAiCall(String(row.id))).row
  } catch (e) {
    callDetailError.value = e
  }
}

const can064 = computed(() => can('api.12.064'))

onMounted(async () => {
  await Promise.all([
    can064.value ? reloadQuotas() : Promise.resolve(),
    can('api.12.065') ? reloadHolds() : Promise.resolve(),
    can('api.12.060') ? reloadCalls() : Promise.resolve(),
  ])
})
</script>

<template>
  <div class="page-container ai-quotas-page" data-test="ui-12-04-page">
    <h1 style="margin: 0; font-size: 24px">调用额度与消耗</h1>
    <p style="margin: 6px 0 0; font-size: 13px; color: var(--el-text-color-secondary)">
      <el-tag size="small" effect="plain">UI-12-04</el-tag>
      API-12-006 / 060 / 064 / 065 / 078 / 082 / 083 · 预算卡勾稽：已用 + 预占 ≤ 上限，剩余 = 上限 − 已用 − 预占（BigInt 精确计算）
    </p>

    <el-tabs v-model="activeQuotaTab" style="margin-top: 12px">
      <!-- 预算卡 -->
      <el-tab-pane label="额度预算与预警（064）" name="budgets">
        <div class="filter-bar">
          <el-input v-model="scopeKeyword" clearable placeholder="按 scope_key 搜索" style="width: 260px" data-test="budget-scope-search" />
          <el-checkbox v-model="warnOnly">仅看预警/超支</el-checkbox>
          <el-button type="primary" plain data-test="quota-refresh-btn" @click="reloadQuotas">刷新预算卡（064）</el-button>
          <div style="flex: 1" />
          <el-button v-if="can('api.12.006')" type="primary" data-test="quota-create-open" @click="openQuotaDialog">新建额度（006）</el-button>
        </div>

        <AiErrorAlert v-if="warningsError" :error="warningsError" @close="warningsError = null" />
        <el-alert v-else-if="warningsSkippedNote" type="info" :closable="false" show-icon :title="warningsSkippedNote" style="margin-bottom: 10px" />
        <el-alert v-else-if="warningsData" type="success" :closable="false" show-icon title="API-12-088 / quota-warnings 预警查询已完成" style="margin-bottom: 10px">
          <pre class="mono sub-text" style="margin: 4px 0 0; white-space: pre-wrap">{{ JSON.stringify(warningsData, null, 2).slice(0, 1500) }}</pre>
        </el-alert>

        <AiErrorAlert :error="quotas.error.value" @refresh="reloadQuotas" @close="quotas.error.value = null" />

        <div v-if="can064" v-loading="quotas.loading.value" class="budget-grid" data-test="budget-grid">
          <el-card v-for="c in budgetCards" :key="String(c.row.id)" shadow="never" class="budget-card" data-test="budget-card">
            <div class="budget-card__head">
              <strong class="mono">{{ c.row.scope_key }}</strong>
              <el-tag size="small" :type="c.budget!.level === 'exhausted' ? 'danger' : c.budget!.level === 'warn' ? 'warning' : 'success'" data-test="budget-level-tag">
                {{ c.budget!.levelLabel }}
              </el-tag>
            </div>
            <el-progress :percentage="c.budget!.progressPercent" :status="c.budget!.level === 'exhausted' ? 'exception' : c.budget!.level === 'warn' ? 'warning' : ''" />
            <div class="budget-numbers">
              <div><span>已用</span><strong data-test="budget-used">{{ c.budget!.usedText }}</strong><em>（{{ c.budget!.usedPct }}）</em></div>
              <div><span>预占</span><strong data-test="budget-reserved">{{ c.budget!.reservedText }}</strong><em>（{{ c.budget!.reservedPct }}）</em></div>
              <div><span>上限</span><strong data-test="budget-cap">{{ c.budget!.capText }}</strong><em>单位 {{ c.row.unit }}</em></div>
              <div><span>剩余</span><strong data-test="budget-remaining">{{ c.budget!.remainingText }}</strong><em>预警线 {{ c.budget!.warnPct }}</em></div>
            </div>
            <p class="sub-text" style="margin: 8px 0">
              周期：{{ formatAiDateTime(c.row.starts_at) }}<br />至 {{ formatAiDateTime(c.row.ends_at) }}
            </p>
            <div style="display: flex; justify-content: space-between; align-items: center">
              <el-button size="small" link type="primary" @click="openQuotaDetail(c.row)">额度详情(082)</el-button>
              <el-button v-if="can('api.12.065')" size="small" link @click="holdQuotaFilter = String(c.row.id); reloadHolds()">查看预占明细(065)</el-button>
            </div>
          </el-card>
        </div>
        <el-empty v-else-if="!can064" :image-size="64" description="当前账号缺少 api.12.064（额度列表）权限点，无法查看预算卡" />
        <el-empty v-else-if="!quotas.loading.value && !budgetCards.length" :image-size="64" description="暂无匹配额度配置（可通过右上角「新建额度」创建）" />

        <div v-if="warningsData" style="margin-top: 12px">
          <el-collapse>
            <el-collapse-item title="额度预警接口返回原始结构（quota-warnings）" name="warn">
              <pre class="mono json-box">{{ JSON.stringify(warningsData, null, 2) }}</pre>
            </el-collapse-item>
          </el-collapse>
        </div>
      </el-tab-pane>

      <!-- 预占台账 065 -->
      <el-tab-pane label="额度预占台账（065）" name="holds">
        <div class="filter-bar">
          <el-select v-model="holdQuotaFilter" clearable filterable placeholder="选择额度（quota_id 服务端过滤）" style="width: 380px" @change="reloadHolds">
            <el-option v-for="q in quotas.items.value" :key="String(q.id)" :label="`${q.scope_key}（${q.unit}）`" :value="String(q.id)" />
          </el-select>
          <el-button type="primary" plain @click="reloadHolds">查询预占（065）</el-button>
        </div>
        <AiErrorAlert :error="holds.error.value" @refresh="reloadHolds" @close="holds.error.value = null" />
        <el-table v-loading="holds.loading.value" :data="filteredHolds" size="small" border data-test="hold-table">
          <el-table-column label="quota_id" min-width="140"><template #default="{ row }"><span class="mono">{{ shortId(row.quota_id) }}</span></template></el-table-column>
          <el-table-column label="call_id" min-width="140"><template #default="{ row }"><span class="mono">{{ shortId(row.call_id) }}</span></template></el-table-column>
          <el-table-column label="预占量 reserved" width="120"><template #default="{ row }"><span class="mono">{{ row.reserved ?? '—' }}</span></template></el-table-column>
          <el-table-column label="实结 charged" width="120"><template #default="{ row }"><span class="mono">{{ row.charged ?? '—（未结算）' }}</span></template></el-table-column>
          <el-table-column label="状态" width="105">
            <template #default="{ row }">
              <el-tag size="small" :type="row.state === 'reserved' ? 'warning' : row.state === 'settled' ? 'success' : 'info'">{{ stateLabel('hold', row.state) }}</el-tag>
            </template>
          </el-table-column>
          <el-table-column label="更新时间" min-width="190"><template #default="{ row }">{{ formatAiDateTime(row.updated_at) }}</template></el-table-column>
          <el-table-column label="操作" width="100">
            <template #default="{ row }">
              <el-button v-if="can('api.12.083')" size="small" link type="primary" @click="openHoldDetail(row)">详情(083)</el-button>
            </template>
          </el-table-column>
        </el-table>
        <el-empty v-if="!holds.loading.value && !filteredHolds.length" :image-size="56" description="暂无额度预占记录" />
        <div style="display: flex; justify-content: flex-end; gap: 8px; margin-top: 10px">
          <el-button size="small" :disabled="!holds.canPrev.value || holds.loading.value" @click="holds.loadPrev">上一页</el-button>
          <el-button size="small" :disabled="!holds.hasMore.value || holds.loading.value" @click="holds.loadNext">下一页</el-button>
        </div>
      </el-tab-pane>

      <!-- 模型调用明细 060 -->
      <el-tab-pane label="模型调用明细（060）" name="calls">
        <div class="filter-bar">
          <el-select v-model="callFilters.state" clearable placeholder="调用状态（服务端 state 白名单过滤）" style="width: 240px" data-test="call-filter-state" @change="reloadCalls">
            <el-option label="执行中 running" value="running" />
            <el-option label="已完成 done" value="done" />
            <el-option label="失败 failed" value="failed" />
          </el-select>
          <el-button type="primary" plain data-test="call-refresh-btn" @click="reloadCalls">查询调用（060）</el-button>
          <el-button text @click="router.push('/ai/workspace')">前往员工智能工作区发起调用</el-button>
        </div>
        <AiErrorAlert :error="calls.error.value" @refresh="reloadCalls" @reset-cursor="reloadCalls" @close="calls.error.value = null" />
        <el-table v-loading="calls.loading.value" :data="calls.items.value" size="small" border data-test="call-table">
          <el-table-column prop="request_no" label="请求编号" min-width="200" />
          <el-table-column label="模型 model_id" min-width="120"><template #default="{ row }"><span class="mono">{{ shortId(row.model_id) }}</span></template></el-table-column>
          <el-table-column label="版本 version_id" min-width="120"><template #default="{ row }"><span class="mono">{{ shortId(row.version_id) }}</span></template></el-table-column>
          <el-table-column label="Tokens（入/出）" width="120">
            <template #default="{ row }"><span class="mono">{{ row.input_tokens ?? '—' }} / {{ row.output_tokens ?? '—' }}</span></template>
          </el-table-column>
          <el-table-column label="模型费用（桩模式）" min-width="185">
            <template #default="{ row }">
              <strong class="mono" data-test="call-actual-fee">{{ modelFeeView(row.actual_fee, row.currency).text }}</strong>
              <el-tag v-if="modelFeeView(row.actual_fee, row.currency).isZero" size="small" type="success" effect="plain" style="margin-left: 4px">桩模式</el-tag>
              <div class="sub-text">{{ modelFeeView(row.actual_fee, row.currency).note }}</div>
            </template>
          </el-table-column>
          <el-table-column label="状态" width="100">
            <template #default="{ row }">
              <el-tag size="small" :type="row.state === 'done' ? 'success' : row.state === 'failed' ? 'danger' : 'warning'">{{ stateLabel('call', row.state) }}</el-tag>
            </template>
          </el-table-column>
          <el-table-column label="开始时间" min-width="180"><template #default="{ row }">{{ formatAiDateTime(row.started_at) }}</template></el-table-column>
          <el-table-column label="操作" width="105" fixed="right">
            <template #default="{ row }">
              <el-button v-if="can('api.12.078')" size="small" link type="primary" data-test="call-detail-btn" @click="openCallDetail(row)">详情(078)</el-button>
            </template>
          </el-table-column>
        </el-table>
        <el-empty v-if="!calls.loading.value && !calls.items.value.length" :image-size="56" description="当前状态下暂无模型调用记录" />
        <div style="display: flex; justify-content: flex-end; gap: 8px; margin-top: 10px">
          <el-button size="small" :disabled="!calls.canPrev.value || calls.loading.value" @click="calls.loadPrev">上一页</el-button>
          <el-button size="small" :disabled="!calls.hasMore.value || calls.loading.value" @click="calls.loadNext">下一页</el-button>
        </div>
      </el-tab-pane>
    </el-tabs>

    <!-- 新建额度 006 -->
    <el-dialog v-model="quotaDialog" title="新建调用额度（API-12-006）" width="680px" :close-on-click-modal="false">
      <AiErrorAlert :error="quotaError" @close="quotaError = null" />
      <el-form label-position="top" @submit.prevent>
        <el-form-item label="额度范围 scope_key（匹配后端额度作用域键，如 channel:<id> / agent:<id> / site:<id>）" :error="quotaErrors.scope_key" required>
          <el-select v-model="quotaForm.scope_key" filterable allow-create default-first-option style="width: 100%" data-test="quota-form-scope">
            <el-option v-for="h in QUOTA_SCOPE_HINTS" :key="h.prefix" :label="`${h.label} — 前缀 ${h.prefix}`" :value="h.prefix" />
          </el-select>
          <p class="sub-text">提示：后端按 version: / channel: / agent:（ID 或 code）/ site: / account: / customer: 前缀匹配额度；选择前缀后请在末尾补全完整键值（如 channel:渠道UUID）。</p>
        </el-form-item>
        <div style="display: grid; grid-template-columns: 1fr 1fr; gap: 12px">
          <el-form-item label="额度单位 unit" :error="quotaErrors.unit" required>
            <el-select v-model="quotaForm.unit" data-test="quota-form-unit">
              <el-option v-for="u in QUOTA_UNITS" :key="u.value" :label="u.label" :value="u.value" />
            </el-select>
          </el-form-item>
          <el-form-item label="额度上限 cap（正十进制字符串，最多 6 位小数）" :error="quotaErrors.cap" required>
            <el-input v-model="quotaForm.cap" class="mono" placeholder="例如 1 或 100.5" data-test="quota-form-cap" />
          </el-form-item>
        </div>
        <el-form-item label="预警比例 warn_ratio（(0, 1] 十进制字符串，默认 0.8）" :error="quotaErrors.warn_ratio">
          <el-input v-model="quotaForm.warn_ratio" class="mono" placeholder="0.8" data-test="quota-form-warn" />
        </el-form-item>
        <div style="display: grid; grid-template-columns: 1fr 1fr; gap: 12px">
          <el-form-item label="开始时间 starts_at" :error="quotaErrors.starts_at" required>
            <el-date-picker v-model="quotaForm.starts_at" type="datetime" value-format="YYYY-MM-DDTHH:mm:ssZ" style="width: 100%" data-test="quota-form-start" />
          </el-form-item>
          <el-form-item label="结束时间 ends_at（同键同单位时段不可重叠）" :error="quotaErrors.ends_at" required>
            <el-date-picker v-model="quotaForm.ends_at" type="datetime" value-format="YYYY-MM-DDTHH:mm:ssZ" style="width: 100%" data-test="quota-form-end" />
          </el-form-item>
        </div>
      </el-form>
      <template #footer>
        <el-button :disabled="quotaBusy" @click="quotaDialog = false">取消</el-button>
        <el-button type="primary" :loading="quotaBusy" data-test="quota-form-submit" @click="submitQuota">创建额度</el-button>
      </template>
    </el-dialog>

    <!-- 详情弹窗 -->
    <el-dialog v-model="quotaDetailOpen" title="额度详情（API-12-082）" width="640px">
      <AiErrorAlert :error="quotaDetailError" @close="quotaDetailError = null" />
      <el-descriptions v-if="quotaDetailRow" :column="1" border size="small">
        <el-descriptions-item v-for="(v, k) in quotaDetailRow" :key="String(k)" :label="String(k)"><span class="mono ai-wrap">{{ typeof v === 'object' && v !== null ? JSON.stringify(v) : String(v ?? '—') }}</span></el-descriptions-item>
      </el-descriptions>
    </el-dialog>
    <el-dialog v-model="holdDetailOpen" title="额度预占详情（API-12-083）" width="640px">
      <AiErrorAlert :error="holdDetailError" @close="holdDetailError = null" />
      <el-descriptions v-if="holdDetailRow" :column="1" border size="small">
        <el-descriptions-item v-for="(v, k) in holdDetailRow" :key="String(k)" :label="String(k)"><span class="mono ai-wrap">{{ typeof v === 'object' && v !== null ? JSON.stringify(v) : String(v ?? '—') }}</span></el-descriptions-item>
      </el-descriptions>
    </el-dialog>
    <el-dialog v-model="callDetailOpen" title="模型调用详情（API-12-078）" width="700px">
      <AiErrorAlert :error="callDetailError" @close="callDetailError = null" />
      <template v-if="callDetailRow">
        <el-descriptions :column="1" border size="small">
          <el-descriptions-item v-for="(v, k) in callDetailRow" :key="String(k)" :label="String(k)">
            <template v-if="k === 'actual_fee' || k === 'estimated_fee'">
              <span class="mono">{{ modelFeeView(v, callDetailRow.currency).text }}</span>
              <span class="sub-text" style="margin-left: 6px">{{ modelFeeView(v, callDetailRow.currency).note }}</span>
            </template>
            <span v-else class="mono ai-wrap">{{ typeof v === 'object' && v !== null ? JSON.stringify(v) : String(v ?? '—') }}</span>
          </el-descriptions-item>
        </el-descriptions>
      </template>
    </el-dialog>
  </div>
</template>

<style scoped>
.filter-bar {
  display: flex;
  flex-wrap: wrap;
  gap: 10px;
  align-items: center;
  margin-bottom: 12px;
}
.budget-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(320px, 1fr));
  gap: 12px;
  min-height: 80px;
}
.budget-card__head {
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: 8px;
  margin-bottom: 10px;
  word-break: break-all;
}
.budget-numbers {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 8px 12px;
  margin-top: 10px;
}
.budget-numbers > div {
  background: var(--el-fill-color-lighter);
  border-radius: 6px;
  padding: 6px 8px;
  display: flex;
  flex-direction: column;
}
.budget-numbers span {
  font-size: 12px;
  color: var(--el-text-color-secondary);
}
.budget-numbers strong {
  font-size: 17px;
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
}
.budget-numbers em {
  font-style: normal;
  font-size: 12px;
  color: var(--el-text-color-secondary);
}
.sub-text {
  font-size: 12px;
  color: var(--el-text-color-secondary);
}
.mono {
  font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
}
.json-box {
  background: var(--el-fill-color-light);
  padding: 10px;
  border-radius: 6px;
  font-size: 12px;
  overflow: auto;
  max-height: 320px;
}
.ai-wrap {
  word-break: break-all;
}
</style>
