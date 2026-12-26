<script setup lang="ts">
import { computed, onMounted, reactive, ref, watch } from 'vue'
import { useRoute } from 'vue-router'
import { ElMessage } from 'element-plus'
import PageHeader from '@/components/PageHeader.vue'
import ErrorBanner from '@/components/ErrorBanner.vue'
import FinStatusPill from '@/components/finance/FinStatusPill.vue'
import FinErrorAlert from '@/components/finance/FinErrorAlert.vue'
import FinActionDialog, { type FinActionTarget } from '@/components/finance/FinActionDialog.vue'
import { finApi, getFinRecord, type FinRow } from '@/lib/apiFinance'
import { IdempotencySession, accountRefView, formatBeijingTime, isUuid, parsePeriodDraft, strOrEmpty } from '@/lib/financeRules'
import { useSessionStore } from '@/stores/session'
import { useCursorList } from '@/composables/useCursorList'
import { useLookups } from '@/composables/useLookups'

const route = useRoute()
const session = useSessionStore()
const lookups = useLookups()

const canPeriodList = computed(() => session.can('API-06-040') || session.canResource('fin_period', 'list'))
const canAccountList = computed(() => session.can('API-06-048') || session.canResource('fin_bank_account', 'list'))
const canProfileList = computed(() => session.can('API-06-064') || session.canResource('fin_account_profile', 'list'))
const canCreatePeriod = computed(() => session.can('API-06-021') || session.canResource('fin_period', 'create'))
const canClosePeriod = computed(() => session.can('API-06-022') || session.canResource('fin_period', 'sm0601-1-a01'))
const canDisableAccount = computed(() => session.can('API-06-025') || session.canResource('fin_bank_account', 'sm0609-1-a01'))
const canEnableAccount = computed(() => session.can('API-06-026') || session.canResource('fin_bank_account', 'sm0609-1-a02'))

const activeTab = ref<'periods' | 'accounts' | 'profiles'>('periods')
const periodsList = useCursorList('fin_period', 20, true)
const accountsList = useCursorList('fin_bank_account', 20, true)
const profilesList = useCursorList('fin_account_profile', 20, true)

const currentEntityId = ref(typeof route.query.entity_id === 'string' ? route.query.entity_id : '')
const periodStatus = ref('')
const accountActive = ref('')

const knownEntityIds = ref<Set<string>>(new Set())

const entityOptions = computed(() => {
  const out: Array<{ id: string; label: string }> = []
  const seen = new Set<string>()
  for (const e of lookups.entities.value) {
    const id = strOrEmpty(e.id)
    if (id && !seen.has(id)) {
      seen.add(id)
      out.push({ id, label: lookups.entityLabel(id) })
    }
  }
  for (const id of Array.from(knownEntityIds.value)) {
    if (!seen.has(id)) {
      seen.add(id)
      out.push({ id, label: lookups.entityLabel(id) })
    }
  }
  return out
})

function rememberEntities(rows: FinRow[]) {
  const next = new Set(knownEntityIds.value)
  for (const r of rows) {
    if (r.entity_id) next.add(strOrEmpty(r.entity_id))
  }
  knownEntityIds.value = next
}

function periodServerFilters(): Record<string, string> {
  const f: Record<string, string> = {}
  if (currentEntityId.value.trim()) f.entity_id = currentEntityId.value.trim()
  if (periodStatus.value) f.status = periodStatus.value
  return f
}

function accountServerFilters(): Record<string, string> {
  const f: Record<string, string> = {}
  if (currentEntityId.value.trim()) f.entity_id = currentEntityId.value.trim()
  if (accountActive.value) f.active = accountActive.value
  return f
}

/** 切换主体：立即清空已加载期间/账户列表、选中行与详情抽屉，再从首页重新拉取。 */
async function switchEntity(entityId: string) {
  if (entityId.trim() !== '' && !isUuid(entityId)) {
    ElMessage.warning('主体 entity_id 须为合法 UUID 或留空（全部主体）')
    return
  }
  currentEntityId.value = entityId.trim()
  periodsList.clear()
  accountsList.clear()
  profilesList.clear()
  periodDetail.value = null
  accountDetail.value = null
  selectedPeriodRow.value = null
  selectedAccountRow.value = null
  profileDetail.value = null
  await reloadCurrentTab(true)
}

async function loadPeriods(reset = true) {
  const ok = await periodsList.reload(periodServerFilters(), reset)
  if (ok) rememberEntities(periodsList.rows.value)
}

async function loadAccounts(reset = true) {
  const ok = await accountsList.reload(accountServerFilters(), reset)
  if (ok) rememberEntities(accountsList.rows.value)
}

async function loadProfiles(reset = true) {
  await profilesList.reload({}, reset)
}

async function reloadCurrentTab(reset = false) {
  if (activeTab.value === 'periods' && canPeriodList.value) await loadPeriods(reset)
  else if (activeTab.value === 'accounts' && canAccountList.value) await loadAccounts(reset)
  else if (activeTab.value === 'profiles' && canProfileList.value) await loadProfiles(reset)
}

watch(activeTab, () => {
  if (activeTab.value === 'periods' && canPeriodList.value && periodsList.rows.value.length === 0) void loadPeriods(true)
  if (activeTab.value === 'accounts' && canAccountList.value && accountsList.rows.value.length === 0) void loadAccounts(true)
  if (activeTab.value === 'profiles' && canProfileList.value && profilesList.rows.value.length === 0) void loadProfiles(true)
})

watch(
  () => session.contextEpoch,
  () => {
    periodsList.clear()
    accountsList.clear()
    profilesList.clear()
    periodDetail.value = null
    accountDetail.value = null
    profileDetail.value = null
    void reloadCurrentTab(true)
  },
)

// 期间详情与关账
const periodDetail = ref<FinRow | null>(null)
const selectedPeriodRow = ref<FinRow | null>(null)
const periodDetailError = ref<unknown | null>(null)

async function openPeriodDetail(row: FinRow) {
  selectedPeriodRow.value = row
  periodDetailError.value = null
  try {
    periodDetail.value = await getFinRecord('fin_period', strOrEmpty(row.id))
  } catch (err) {
    periodDetail.value = row
    periodDetailError.value = err
  }
}

const closeDialogVisible = ref(false)
const closeTargets = ref<FinActionTarget[]>([])

function openClosePeriod(row: FinRow | null) {
  if (!row) return
  closeTargets.value = [
    {
      id: strOrEmpty(row.id),
      label: `${strOrEmpty(row.starts_on)} ～ ${strOrEmpty(row.ends_on)}`,
      rowVersion: Number(row.row_version) || 1,
      subtitle: `主体 ${strOrEmpty(row.entity_id).slice(0, 8)} · 状态 ${strOrEmpty(row.status)}`,
      meta: row,
    },
  ]
  closeDialogVisible.value = true
}

function exceptionsSummary(val: unknown): string {
  if (val === null || val === undefined) return '0 项（无未清差异记录）'
  if (Array.isArray(val)) return val.length === 0 ? '0 项未清事项' : `${val.length} 项未清事项`
  if (typeof val === 'object') {
    const keys = Object.keys(val as Record<string, unknown>)
    return keys.length ? `${keys.length} 项差异（${keys.slice(0, 3).join('、')}）` : '0 项未清事项'
  }
  return String(val)
}

// 新建期间弹窗
const periodCreateVisible = ref(false)
const periodForm = reactive({ entity_id: '', starts_on: '', ends_on: '' })
const periodCreateError = ref('')
const periodCreateErrObj = ref<unknown | null>(null)
const periodSubmitting = ref(false)
const periodIdem = new IdempotencySession()

function openPeriodCreate() {
  periodIdem.rotate()
  periodForm.entity_id = currentEntityId.value
  periodForm.starts_on = ''
  periodForm.ends_on = ''
  periodCreateError.value = ''
  periodCreateErrObj.value = null
  periodCreateVisible.value = true
}

async function submitPeriodCreate() {
  periodCreateError.value = ''
  periodCreateErrObj.value = null
  const v = parsePeriodDraft(periodForm)
  if (!v.ok || !v.body) {
    periodCreateError.value = Object.values(v.errors)[0] || '期间参数非法'
    return
  }
  periodSubmitting.value = true
  try {
    await finApi.createPeriod(v.body, periodIdem.key)
    ElMessage.success('财务期间已建立（状态 open）')
    periodCreateVisible.value = false
    await loadPeriods(true)
  } catch (err) {
    periodCreateErrObj.value = err
    periodIdem.noteOutcome(err)
  } finally {
    periodSubmitting.value = false
  }
}

// 账户详情与启停、TBD-79 新建账户
const accountDetail = ref<FinRow | null>(null)
const selectedAccountRow = ref<FinRow | null>(null)
const accountDetailError = ref<unknown | null>(null)

async function openAccountDetail(row: FinRow) {
  selectedAccountRow.value = row
  accountDetailError.value = null
  try {
    accountDetail.value = await getFinRecord('fin_bank_account', strOrEmpty(row.id))
  } catch (err) {
    accountDetail.value = row
    accountDetailError.value = err
  }
}

const accountActionVisible = ref(false)
const accountActionKind = ref<'bank-disable' | 'bank-enable'>('bank-disable')
const accountActionTargets = ref<FinActionTarget[]>([])

function openAccountAction(row: FinRow, kind: 'bank-disable' | 'bank-enable') {
  accountActionKind.value = kind
  accountActionTargets.value = [
    {
      id: strOrEmpty(row.id),
      label: `${strOrEmpty(row.code)} · ${strOrEmpty(row.institution)}`,
      rowVersion: Number(row.row_version) || 1,
      subtitle: `户名 ${strOrEmpty(row.owner_name)} · 币种 ${strOrEmpty(row.currency)}`,
      meta: row,
    },
  ]
  accountActionVisible.value = true
}

const accountCreateVisible = ref(false)
const accountCreateForm = reactive({
  entity_id: '',
  code: '',
  institution: '',
  owner_name: '',
  account_ref: '',
  currency: 'CNY',
})

const accountCreateErrors = computed(() => {
  const e: Record<string, string> = {}
  if (!isUuid(accountCreateForm.entity_id)) e.entity_id = '主体须为合法 UUID'
  if (!accountCreateForm.code.trim() || accountCreateForm.code.trim().length > 64) e.code = '账户编码必填且不超过 64 字符'
  if (!accountCreateForm.institution.trim() || accountCreateForm.institution.trim().length > 128) e.institution = '开户机构必填且不超过 128 字符'
  if (!accountCreateForm.owner_name.trim() || accountCreateForm.owner_name.trim().length > 128) e.owner_name = '户名必填且不超过 128 字符'
  if (!accountCreateForm.account_ref.trim() || accountCreateForm.account_ref.trim().length > 96) e.account_ref = '账号/账户引用必填且不超过 96 字符'
  if (!/^[A-Z]{3}$/.test(accountCreateForm.currency.trim().toUpperCase())) e.currency = '币种须为 3 位大写字母（如 CNY）'
  return e
})

function openAccountCreate() {
  accountCreateForm.entity_id = currentEntityId.value
  accountCreateForm.code = ''
  accountCreateForm.institution = ''
  accountCreateForm.owner_name = ''
  accountCreateForm.account_ref = ''
  accountCreateForm.currency = 'CNY'
  accountCreateVisible.value = true
}

// 收款资料关联详情
const profileDetail = ref<FinRow | null>(null)
const profileError = ref<unknown | null>(null)

async function openProfileDetail(row: FinRow) {
  profileError.value = null
  try {
    profileDetail.value = await getFinRecord('fin_account_profile', strOrEmpty(row.id))
  } catch (err) {
    profileDetail.value = row
    profileError.value = err
  }
}

onMounted(async () => {
  await lookups.loadEntities()
  if (canPeriodList.value) {
    activeTab.value = 'periods'
    await loadPeriods(true)
  } else if (canAccountList.value) {
    activeTab.value = 'accounts'
    await loadAccounts(true)
  }
})
</script>

<template>
  <div class="fin-page" data-testid="page-UI-06-03">
    <PageHeader title="账期与资金账户" ui-code="UI-06-03" description="按签约主体分栏切换财务期间、资金账户与收款资料关联（REQ-06）" />

    <!-- 顶部主体分栏切换器 -->
    <el-card shadow="never" class="mb12" data-testid="entity-switcher-card">
      <template #header>
        <div class="card-head">
          <span>签约主体分栏</span>
          <span class="muted-sm">切换主体立即清空已加载期间/账户、选中行与详情抽屉，并从首页重新拉取（服务端隔离实体数据）</span>
        </div>
      </template>
      <el-radio-group :model-value="currentEntityId" class="entity-btns" data-testid="entity-segmented" @change="(v: unknown) => switchEntity(String(v))">
        <el-radio-button value="">全部主体</el-radio-button>
        <el-radio-button v-for="e in entityOptions" :key="e.id" :value="e.id">{{ e.label }}</el-radio-button>
      </el-radio-group>
      <div class="entity-manual">
        <span>当前主体筛选：</span>
        <el-input :model-value="currentEntityId" placeholder="输入主体 UUID 过滤（留空查看全部授权主体）" style="width: 360px" @change="(v: string) => switchEntity(v)" />
        <el-button size="small" @click="() => switchEntity(currentEntityId)">应用</el-button>
      </div>
    </el-card>

    <el-tabs v-model="activeTab">
      <!-- 页签 periods -->
      <el-tab-pane v-if="canPeriodList" label="财务期间" name="periods">
        <el-card shadow="never">
          <div class="flex-between mb10">
            <el-form inline @submit.prevent>
              <el-form-item label="期间状态">
                <el-select v-model="periodStatus" clearable placeholder="全部" style="width: 130px">
                  <el-option label="开放（open）" value="open" />
                  <el-option label="关闭（closed）" value="closed" />
                </el-select>
              </el-form-item>
              <el-button type="primary" plain :loading="periodsList.loading.value" @click="loadPeriods(true)">查询</el-button>
            </el-form>
            <el-button v-if="canCreatePeriod" type="primary" data-testid="btn-create-period" @click="openPeriodCreate">新建财务期间</el-button>
          </div>
          <ErrorBanner :error="periodsList.error.value" :retryable="true" @retry="loadPeriods(false)" />

          <el-table :data="periodsList.rows.value" v-loading="periodsList.loading.value" stripe border row-key="id" data-testid="periods-table">
            <el-table-column label="起止日期（starts_on ～ ends_on）" min-width="200">
              <template #default="{ row }">{{ strOrEmpty(row.starts_on) }} ～ {{ strOrEmpty(row.ends_on) }}</template>
            </el-table-column>
            <el-table-column label="主体" min-width="120">
              <template #default="{ row }">{{ lookups.entityLabel(row.entity_id) }}</template>
            </el-table-column>
            <el-table-column label="状态" width="100">
              <template #default="{ row }">
                <FinStatusPill kind="period" :value="row.status" />
                <div v-if="row.status === 'closed'" class="muted-xs">终态不可重开</div>
              </template>
            </el-table-column>
            <el-table-column label="关账人 / 关账时间" min-width="160">
              <template #default="{ row }">
                <div>{{ row.closed_by ? lookups.employeeName(row.closed_by) : '—' }}</div>
                <div class="muted-xs">{{ row.closed_at ? formatBeijingTime(row.closed_at) : '—' }}</div>
              </template>
            </el-table-column>
            <el-table-column label="未清差异摘要（详情 065）" min-width="170">
              <template #default="{ row }">{{ exceptionsSummary(row.exceptions) }}</template>
            </el-table-column>
            <el-table-column label="操作" width="200" fixed="right">
              <template #default="{ row }">
                <el-space size="small">
                  <el-button link size="small" type="primary" @click="openPeriodDetail(row)">详情</el-button>
                  <el-button v-if="row.status === 'open' && canClosePeriod" link size="small" type="warning" data-testid="period-close-btn" @click="openClosePeriod(row)">关账</el-button>
                </el-space>
              </template>
            </el-table-column>
          </el-table>
          <div class="pager mt10">
            <span class="muted">第 {{ periodsList.pageIndex.value }} 页 · 本页 {{ periodsList.rows.value.length }} 条 · {{ periodsList.hasMore.value ? '还有下一页' : '已到末页' }}</span>
            <el-space>
              <el-button size="small" :disabled="periodsList.pageIndex.value <= 1" @click="periodsList.prev(periodServerFilters())">上一页</el-button>
              <el-button size="small" :disabled="!periodsList.hasMore.value" @click="periodsList.next(periodServerFilters())">下一页</el-button>
            </el-space>
          </div>
        </el-card>
      </el-tab-pane>

      <!-- 页签 accounts -->
      <el-tab-pane v-if="canAccountList" label="资金账户" name="accounts">
        <el-card shadow="never">
          <div class="flex-between mb10">
            <el-form inline @submit.prevent>
              <el-form-item label="启用状态（active）">
                <el-select v-model="accountActive" clearable placeholder="全部" style="width: 130px">
                  <el-option label="启用（true）" value="true" />
                  <el-option label="停用（false）" value="false" />
                </el-select>
              </el-form-item>
              <el-button type="primary" plain :loading="accountsList.loading.value" @click="loadAccounts(true)">查询</el-button>
            </el-form>
            <el-button type="primary" plain data-testid="btn-open-account-create" @click="openAccountCreate">新建资金账户</el-button>
          </div>
          <ErrorBanner :error="accountsList.error.value" :retryable="true" @retry="loadAccounts(false)" />

          <el-table :data="accountsList.rows.value" v-loading="accountsList.loading.value" stripe border row-key="id" data-testid="accounts-table">
            <el-table-column label="账户编码 / 开户机构" min-width="170">
              <template #default="{ row }">
                <div><strong>{{ strOrEmpty(row.code) }}</strong></div>
                <div class="muted-xs">{{ strOrEmpty(row.institution) }}</div>
              </template>
            </el-table-column>
            <el-table-column label="户名" min-width="150">
              <template #default="{ row }">{{ strOrEmpty(row.owner_name) }}</template>
            </el-table-column>
            <el-table-column label="账户尾号（account_ref 受控展示）" min-width="185">
              <template #default="{ row }">
                <div class="ref-cell">
                  <span class="mono ref-text" data-testid="account-ref-text">{{ accountRefView(row.account_ref).text }}</span>
                  <el-tag size="small" :type="accountRefView(row.account_ref).masked ? 'info' : 'warning'" effect="plain">
                    {{ accountRefView(row.account_ref).masked ? '已掩码' : 'full 字段权限' }}
                  </el-tag>
                </div>
              </template>
            </el-table-column>
            <el-table-column label="币种" prop="currency" width="80" />
            <el-table-column label="状态" width="100">
              <template #default="{ row }"><FinStatusPill kind="active" :value="row.active" /></template>
            </el-table-column>
            <el-table-column label="创建时间" min-width="150">
              <template #default="{ row }">{{ formatBeijingTime(row.created_at) }}</template>
            </el-table-column>
            <el-table-column label="操作" width="190" fixed="right">
              <template #default="{ row }">
                <el-space size="small">
                  <el-button link size="small" type="primary" @click="openAccountDetail(row)">详情</el-button>
                  <el-button v-if="row.active === true || row.active === 'true'" v-show="canDisableAccount" link size="small" type="warning" data-testid="account-disable-btn" @click="openAccountAction(row, 'bank-disable')">停用</el-button>
                  <el-button v-else v-show="canEnableAccount" link size="small" type="success" data-testid="account-enable-btn" @click="openAccountAction(row, 'bank-enable')">启用</el-button>
                </el-space>
              </template>
            </el-table-column>
          </el-table>
          <div class="pager mt10">
            <span class="muted">第 {{ accountsList.pageIndex.value }} 页 · 本页 {{ accountsList.rows.value.length }} 条 · {{ accountsList.hasMore.value ? '还有下一页' : '已到末页' }}</span>
            <el-space>
              <el-button size="small" :disabled="accountsList.pageIndex.value <= 1" @click="accountsList.prev(accountServerFilters())">上一页</el-button>
              <el-button size="small" :disabled="!accountsList.hasMore.value" @click="accountsList.next(accountServerFilters())">下一页</el-button>
            </el-space>
          </div>
        </el-card>
      </el-tab-pane>

      <!-- 页签 profiles -->
      <el-tab-pane v-if="canProfileList" label="收款资料关联" name="profiles">
        <el-card shadow="never">
          <ErrorBanner :error="profilesList.error.value" :retryable="true" @retry="loadProfiles(true)" />
          <el-alert v-if="profilesList.rows.value.length === 0 && !profilesList.loading.value" type="info" :closable="false" title="暂无关联的收款资料版本记录" description="本页无新建/解绑按钮（无正式写接口）。`sys_bank_account` 未建期间 `profile_id` 仅显示引用 ID/状态说明。" />
          <el-table v-else :data="profilesList.rows.value" v-loading="profilesList.loading.value" stripe border @row-click="openProfileDetail">
            <el-table-column label="关联账户 account_id" min-width="220">
              <template #default="{ row }"><span class="mono">{{ strOrEmpty(row.account_id) }}</span></template>
            </el-table-column>
            <el-table-column label="收款资料引用 profile_id" min-width="220">
              <template #default="{ row }">
                <span class="mono">{{ strOrEmpty(row.profile_id) }}</span>
                <div class="muted-xs">引用编号（sys_bank_account 未建期间仅作引用标识）</div>
              </template>
            </el-table-column>
            <el-table-column label="开始/关联时间（linked_at）" width="170">
              <template #default="{ row }">{{ formatBeijingTime(row.linked_at || row.started_at) }}</template>
            </el-table-column>
            <el-table-column label="结束时间（ended_at）" width="170">
              <template #default="{ row }">{{ row.ended_at ? formatBeijingTime(row.ended_at) : '当前有效（未结束）' }}</template>
            </el-table-column>
          </el-table>
        </el-card>
      </el-tab-pane>
    </el-tabs>

    <!-- 期间详情卡片/抽屉 -->
    <el-drawer :model-value="Boolean(periodDetail)" title="财务期间详情（API-06-065）" size="520px" @close="periodDetail = null">
      <FinErrorAlert :error="periodDetailError" title="详情读取" @clear="periodDetailError = null" />
      <template v-if="periodDetail">
        <el-descriptions :column="1" border size="small">
          <el-descriptions-item v-for="(v, k) in periodDetail" :key="String(k)" :label="String(k)">
            <span v-if="k === 'exceptions'">{{ exceptionsSummary(v) }}（原始：{{ JSON.stringify(v) }}）</span>
            <span v-else class="mono">{{ strOrEmpty(v) }}</span>
          </el-descriptions-item>
        </el-descriptions>
        <div v-if="periodDetail.status === 'open' && canClosePeriod" class="mt12">
          <el-button type="warning" data-testid="drawer-period-close" @click="openClosePeriod(periodDetail)">关账</el-button>
        </div>
        <p v-if="periodDetail.status === 'closed'" class="muted">该期间已关闭（终态），不提供重开按钮。后续只能查询历史凭证，纠错请在开放期办理调整。</p>
      </template>
    </el-drawer>

    <!-- 账户详情抽屉 -->
    <el-drawer :model-value="Boolean(accountDetail)" title="资金账户详情（API-06-073）" size="500px" @close="accountDetail = null">
      <FinErrorAlert :error="accountDetailError" title="详情读取" @clear="accountDetailError = null" />
      <template v-if="accountDetail">
        <el-descriptions :column="1" border size="small">
          <el-descriptions-item v-for="(v, k) in accountDetail" :key="String(k)" :label="String(k)">
            <span v-if="k === 'account_ref'">{{ accountRefView(v).text }}（{{ accountRefView(v).masked ? '服务端掩码' : '字段权限 full' }}）</span>
            <span v-else class="mono">{{ strOrEmpty(v) }}</span>
          </el-descriptions-item>
        </el-descriptions>
        <div class="mt12">
          <el-space>
            <el-button v-if="(accountDetail.active === true || accountDetail.active === 'true') && canDisableAccount" type="warning" @click="openAccountAction(accountDetail, 'bank-disable')">停用</el-button>
            <el-button v-if="(accountDetail.active === false || accountDetail.active === 'false') && canEnableAccount" type="success" @click="openAccountAction(accountDetail, 'bank-enable')">启用</el-button>
          </el-space>
        </div>
      </template>
    </el-drawer>

    <!-- 收款资料详情抽屉 -->
    <el-drawer :model-value="Boolean(profileDetail)" title="收款资料关联详情（API-06-089）" size="480px" @close="profileDetail = null">
      <FinErrorAlert :error="profileError" title="详情读取" @clear="profileError = null" />
      <el-descriptions v-if="profileDetail" :column="1" border size="small">
        <el-descriptions-item v-for="(v, k) in profileDetail" :key="String(k)" :label="String(k)">{{ strOrEmpty(v) }}</el-descriptions-item>
      </el-descriptions>
    </el-drawer>

    <!-- 新建财务期间弹窗 -->
    <el-dialog v-model="periodCreateVisible" title="新建财务期间（API-06-021）" width="520px" :close-on-click-modal="false" data-testid="period-create-dialog">
      <el-form label-position="top" @submit.prevent>
        <el-form-item label="主体 entity_id（默认为当前分栏主体）" required>
          <el-input v-model="periodForm.entity_id" placeholder="主体 UUID" />
        </el-form-item>
        <el-form-item label="开始日期 starts_on（YYYY-MM-DD）" required>
          <el-date-picker v-model="periodForm.starts_on" type="date" value-format="YYYY-MM-DD" style="width: 100%" />
        </el-form-item>
        <el-form-item label="结束日期 ends_on（YYYY-MM-DD，须 >= starts_on）" required>
          <el-date-picker v-model="periodForm.ends_on" type="date" value-format="YYYY-MM-DD" style="width: 100%" />
        </el-form-item>
        <p class="muted">同主体 starts_on 重复返回 409 06_021_DUPLICATE；区间重叠返回 422 06_021_CONSTRAINT（同主体期间不可重叠）。初始状态由服务端置为 open。</p>
        <FinErrorAlert :error="periodCreateErrObj" title="新建财务期间" @retry="submitPeriodCreate" @clear="periodCreateErrObj = null" />
        <el-alert v-if="periodCreateError" type="error" :title="periodCreateError" :closable="false" show-icon />
      </el-form>
      <template #footer>
        <el-button @click="periodCreateVisible = false">取消</el-button>
        <el-button type="primary" :loading="periodSubmitting" data-testid="period-create-submit" @click="submitPeriodCreate">建立期间</el-button>
      </template>
    </el-dialog>

    <!-- 新建资金账户（TBD-79 A 提交硬置灰，不做假提交） -->
    <el-dialog v-model="accountCreateVisible" title="新建资金账户（建档表单预置 · TBD-79）" width="640px" data-testid="account-create-dialog">
      <el-alert
        type="warning"
        :closable="false"
        show-icon
        title="资金账户建档接口尚未列入正式 API-06 契约，当前请由财务主管通过受控初始化建档流程创建；获批接口后此处自动启用"
        description="下方提交按钮已按 TBD-79 A 口径置灰禁用：本弹窗不会向任何地址发送写请求、不做假成功提示。"
        class="mb12"
        data-testid="tbd79-notice"
      />
      <el-form label-position="top" @submit.prevent>
        <el-form-item label="签约主体 entity_id" :error="accountCreateErrors.entity_id" required>
          <el-input v-model="accountCreateForm.entity_id" placeholder="主体 UUID" />
        </el-form-item>
        <el-row :gutter="12">
          <el-col :span="8">
            <el-form-item label="账户编码 code（≤64）" :error="accountCreateErrors.code" required>
              <el-input v-model="accountCreateForm.code" maxlength="64" />
            </el-form-item>
          </el-col>
          <el-col :span="16">
            <el-form-item label="开户机构 institution（≤128）" :error="accountCreateErrors.institution" required>
              <el-input v-model="accountCreateForm.institution" maxlength="128" />
            </el-form-item>
          </el-col>
        </el-row>
        <el-row :gutter="12">
          <el-col :span="10">
            <el-form-item label="户名 owner_name（≤128）" :error="accountCreateErrors.owner_name" required>
              <el-input v-model="accountCreateForm.owner_name" maxlength="128" />
            </el-form-item>
          </el-col>
          <el-col :span="10">
            <el-form-item label="账号/账户引用 account_ref（≤96）" :error="accountCreateErrors.account_ref" required>
              <el-input v-model="accountCreateForm.account_ref" maxlength="96" />
            </el-form-item>
          </el-col>
          <el-col :span="4">
            <el-form-item label="币种" :error="accountCreateErrors.currency" required>
              <el-input v-model="accountCreateForm.currency" maxlength="3" />
            </el-form-item>
          </el-col>
        </el-row>
      </el-form>
      <template #footer>
        <el-button @click="accountCreateVisible = false">关闭</el-button>
        <el-tooltip content="TBD-79：资金账户建档接口尚未列入正式 API-06 契约，提交按钮禁用" placement="top">
          <span>
            <el-button type="primary" disabled data-testid="account-create-submit">提交建档（接口未开放）</el-button>
          </span>
        </el-tooltip>
      </template>
    </el-dialog>

    <FinActionDialog
      v-model="closeDialogVisible"
      kind="period-close"
      title="期间关账确认（SM0601-1-A01 / API-06-022）"
      :items="closeTargets"
      resource="fin_period"
      @done="() => { periodDetail = null; void loadPeriods(false) }"
    />
    <FinActionDialog
      v-model="accountActionVisible"
      :kind="accountActionKind"
      :title="accountActionKind === 'bank-disable' ? '停用资金账户（SM0609-1-A01）' : '启用资金账户（SM0609-1-A02）'"
      :items="accountActionTargets"
      resource="fin_bank_account"
      @done="() => { accountDetail = null; void loadAccounts(false) }"
    />
  </div>
</template>

<style scoped>
.fin-page {
  padding: 4px 0 24px;
}
.mb12 {
  margin-bottom: 12px;
}
.mb10 {
  margin-bottom: 10px;
}
.mt12 {
  margin-top: 12px;
}
.mt10 {
  margin-top: 10px;
}
.card-head {
  display: flex;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: 8px;
  font-weight: 600;
}
.entity-btns {
  margin-bottom: 10px;
  display: flex;
  flex-wrap: wrap;
  row-gap: 8px;
}
.entity-manual {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 13px;
  flex-wrap: wrap;
}
.muted {
  font-size: 12px;
  color: var(--el-text-color-secondary);
}
.muted-xs {
  font-size: 11px;
  color: var(--el-text-color-secondary);
}
.muted-sm {
  font-size: 12px;
  color: var(--el-text-color-secondary);
  font-weight: normal;
}
.flex-between {
  display: flex;
  justify-content: space-between;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
}
.ref-cell {
  display: flex;
  align-items: center;
  gap: 6px;
}
.ref-text {
  font-weight: 600;
}
.mono {
  font-family: var(--hope-font-mono, monospace);
}
.pager {
  display: flex;
  justify-content: space-between;
  align-items: center;
}
</style>
