<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { ElMessage } from 'element-plus'
import { useSessionStore } from '@/stores/session'
import {
  createWfDelegation,
  getWfDelegation,
  listWfDelegations,
  revokeWfDelegation,
} from '@/lib/apiWorkflow'
import {
  APPROVAL_RESOURCE_SPECS,
  WF_DELEGATION_VALIDITY_META,
  metaOf,
  wfPerm,
} from '@/lib/workflowCatalog'
import {
  cursorNavCanPrev,
  cursorNavInit,
  cursorNavNext,
  cursorNavPrev,
  cursorNavReset,
  deriveDelegationValidity,
  formatDateTime,
  isStaleVersionError,
  isUuid,
  objLabel,
  shortUuid,
  validateDelegationForm,
  validateReasonText,
  type CursorNav,
} from '@/lib/workflowRules'
import WfErrorAlert from '@/components/workflow/WfErrorAlert.vue'
import WfTag from '@/components/workflow/WfTag.vue'
import WfSmPanel from '@/components/workflow/WfSmPanel.vue'
import EmployeeSelect from '@/components/workflow/EmployeeSelect.vue'

const session = useSessionStore()
const can = (code: string) => session.can(code)

// ---------- 列表（029）双视角：我发出的 / 我受托的 / 全部可见 ----------
const viewMode = ref<'from' | 'to' | 'all'>('from')
const validityFilter = ref('')
const limit = ref(20)
const listLoading = ref(false)
const listError = ref<unknown>(null)
const rows = ref<Array<Record<string, unknown>>>([])
const hasMore = ref(false)
const cursor = ref<string | null>(null)
const nav = ref<CursorNav>(cursorNavInit())

function currentValidity(row: Record<string, unknown>): string {
  return deriveDelegationValidity(row, new Date().toISOString())
}

const filteredRows = computed(() => {
  if (!validityFilter.value) return rows.value
  return rows.value.filter((r) => currentValidity(r) === validityFilter.value)
})

async function loadList(reset = false) {
  if (!can(wfPerm(29))) {
    rows.value = []
    return
  }
  if (reset) {
    nav.value = cursorNavReset()
    cursor.value = null
  }
  listLoading.value = true
  listError.value = null
  try {
    const filters: Record<string, unknown> = {}
    const myEmp = session.me?.employee_id || ''
    if (viewMode.value === 'from' && myEmp) filters.from_id = myEmp
    if (viewMode.value === 'to' && myEmp) filters.to_id = myEmp
    const res = await listWfDelegations(filters, { limit: limit.value, cursor: cursor.value })
    rows.value = res.items
    hasMore.value = res.hasMore
    cursor.value = res.nextCursor
  } catch (e) {
    listError.value = e
  } finally {
    listLoading.value = false
  }
}

function pageNext() {
  if (!hasMore.value || !cursor.value) return
  nav.value = cursorNavNext(nav.value, cursor.value)
  cursor.value = nav.value.current
  void loadList(false)
}
function pagePrev() {
  nav.value = cursorNavPrev(nav.value)
  cursor.value = nav.value.current
  void loadList(false)
}

// ---------- 新建委托（009） ----------
const createVisible = ref(false)
const createSaving = ref(false)
const createError = ref<unknown>(null)
const createForm = reactive({
  to_id: '',
  resources: [] as string[],
  deptText: '',
  max_amount: '',
  starts_at: '',
  ends_at: '',
})

function openCreate() {
  createError.value = null
  createForm.to_id = ''
  createForm.resources = ['ct_version', 'svc_charge']
  createForm.deptText = ''
  createForm.max_amount = ''
  const now = Date.now()
  createForm.starts_at = new Date(now).toISOString()
  createForm.ends_at = new Date(now + 7 * 24 * 3600 * 1000).toISOString()
  createVisible.value = true
}

const createPreError = computed(() =>
  validateDelegationForm({
    toId: createForm.to_id,
    selfEmployeeId: session.me?.employee_id || null,
    resources: createForm.resources,
    maxAmount: createForm.max_amount,
    startsAt: createForm.starts_at,
    endsAt: createForm.ends_at,
  }),
)

let lastCreateRetry: (() => Promise<void>) | null = null
async function submitCreate() {
  if (createSaving.value) return
  if (createPreError.value) {
    createError.value = Object.assign(new Error(createPreError.value), { code: 'INVALID_FIELD', status: 422 })
    return
  }
  const deptIds = createForm.deptText.split(/[,，\s]+/).map((s) => s.trim()).filter(Boolean)
  for (const d of deptIds) {
    if (!isUuid(d)) {
      createError.value = Object.assign(new Error(`部门范围 dept_ids 包含非 UUID 值：${d}`), { code: 'INVALID_FIELD', status: 422 })
      return
    }
  }
  const input = {
    to_id: createForm.to_id.trim(),
    scope: { resources: [...createForm.resources], ...(deptIds.length ? { dept_ids: deptIds } : {}) },
    max_amount: createForm.max_amount.trim() || null,
    starts_at: new Date(createForm.starts_at).toISOString(),
    ends_at: new Date(createForm.ends_at).toISOString(),
  }
  lastCreateRetry = () => doCreate(input)
  await doCreate(input)
}

async function doCreate(input: Parameters<typeof createWfDelegation>[0]) {
  if (createSaving.value) return
  createSaving.value = true
  createError.value = null
  try {
    await createWfDelegation(input)
    ElMessage.success('限时委托已创建（planned/active 状态由服务端有效期派生；开始时间到达即生效）')
    createVisible.value = false
    await loadList(true)
  } catch (e) {
    createError.value = e
  } finally {
    createSaving.value = false
  }
}

// ---------- 委托详情（043） ----------
const detailVisible = ref(false)
const detailData = ref<Record<string, unknown> | null>(null)
const detailLoading = ref(false)
const detailError = ref<unknown>(null)
let detailTargetId = ''

async function openDetail(row: Record<string, unknown>) {
  if (!can(wfPerm(43))) return
  detailTargetId = String(row.id)
  detailData.value = { ...row }
  detailVisible.value = true
  detailLoading.value = true
  detailError.value = null
  try {
    const res = await getWfDelegation(detailTargetId)
    detailData.value = res.data
  } catch (e) {
    detailError.value = e
  } finally {
    detailLoading.value = false
  }
}

// ---------- 撤销委托（053） ----------
const revokeVisible = ref(false)
const revokeSaving = ref(false)
const revokeError = ref<unknown>(null)
const revokeReason = ref('')
const revokeTarget = ref<{ id: string; row_version: number; label: string; validity: string; from_id?: string } | null>(null)
const revokeConfirmed = ref(false)
const revokeCompareRows = ref<Array<{ field: string; before: unknown; after: unknown; critical: boolean }>>([])

function openRevoke(row?: Record<string, unknown>) {
  if (row) {
    revokeTarget.value = {
      id: String(row.id),
      row_version: Number(row.row_version || 1),
      label: `${shortUuid(row.from_id)} → ${shortUuid(row.to_id)}`,
      validity: currentValidity(row),
      from_id: String(row.from_id || ''),
    }
  } else {
    revokeTarget.value = {
      id: byIdTarget.value.trim(),
      row_version: byIdRowVersion.value,
      label: `手动输入委托 ${shortUuid(byIdTarget.value.trim())}`,
      validity: byIdValidity.value,
    }
  }
  revokeReason.value = ''
  revokeError.value = null
  revokeCompareRows.value = []
  revokeConfirmed.value = false
  revokeVisible.value = true
}

async function handleRevokeRefresh() {
  const t = revokeTarget.value
  if (!t) return
  try {
    let freshRv: number | null = null
    if (can(wfPerm(43))) {
      const d = await getWfDelegation(t.id)
      freshRv = Number(d.data.row_version || 0) || null
    } else {
      await loadList(false)
      const found = rows.value.find((r) => String(r.id) === String(t.id))
      if (found) freshRv = Number(found.row_version || 0) || null
    }
    if (freshRv === null && can(wfPerm(29))) {
      // 当前筛选视角可能不含该委托，按 ID 直查列表接口
      const res = await listWfDelegations({ id: t.id }, { limit: 10 })
      const found = res.items.find((r) => String(r.id) === String(t.id))
      if (found) freshRv = Number(found.row_version || 0) || null
    }
    if (freshRv === null) {
      ElMessage.warning('当前账号权限下未能读取该委托的最新 row_version，请手动核对列表或关闭弹窗后重试。')
      return
    }
    revokeTarget.value = { ...t, row_version: freshRv }
    byIdRowVersion.value = freshRv
    revokeCompareRows.value = [
      { field: 'If-Match 委托 row_version', before: '原缓存版本已过期', after: `已刷新为 row_version=${freshRv}`, critical: true },
      { field: '撤销原因 reason', before: revokeReason.value || '—', after: '本地原因已保留（未自动重提）', critical: false },
    ]
    revokeError.value = null
    ElMessage.info(`已重新读取委托最新 row_version=${freshRv}（撤销原因已保留，未自动重提），请重新勾选确认后手动提交。`)
  } catch (e) {
    revokeError.value = e
  }
}

let lastRevokeRetry: (() => Promise<void>) | null = null
async function submitRevoke() {
  const t = revokeTarget.value
  if (!t || revokeSaving.value || !revokeConfirmed.value) return
  const err = validateReasonText(revokeReason.value, '撤销原因', 500)
  if (!isUuid(t.id) || err) {
    revokeError.value = Object.assign(new Error(err || '委托 ID 须为合法 UUID'), { code: 'INVALID_FIELD', status: 422 })
    return
  }
  const reason = revokeReason.value.trim()
  lastRevokeRetry = () => doRevoke(t.id, reason, t.row_version)
  await doRevoke(t.id, reason, t.row_version)
}

async function doRevoke(id: string, reason: string, rv: number) {
  if (revokeSaving.value) return
  revokeSaving.value = true
  revokeError.value = null
  try {
    await revokeWfDelegation(id, reason, rv)
    ElMessage.success('委托已提前撤销（未办受托任务处理与状态以服务端为准；派生 A03/A04 已原子记录撤销时间与原因）')
    revokeVisible.value = false
    await loadList(false)
  } catch (e) {
    revokeError.value = e
    if (isStaleVersionError(e)) {
      revokeCompareRows.value = [
        { field: 'If-Match 委托 row_version', before: `本地 row_version=${rv}`, after: '委托已被并发修改（点击「以最新版为基础重新编辑」刷新）', critical: true },
        { field: '撤销原因 reason', before: reason, after: '本地原因已保留（不自动重提）', critical: false },
      ]
    } else {
      revokeCompareRows.value = []
    }
  } finally {
    revokeSaving.value = false
  }
}

// ---------- 无 029 权限时的按 ID 查询/撤销入口 ----------
const byIdTarget = ref('')
const byIdRowVersion = ref(1)
const byIdValidity = ref<'planned' | 'active'>('active')

async function lookupById() {
  if (!isUuid(byIdTarget.value.trim())) return
  if (can(wfPerm(43))) {
    await openDetail({ id: byIdTarget.value.trim() })
  }
}

onMounted(() => {
  void loadList(true)
})
</script>

<template>
  <div class="page" data-ui-code="UI-10-06" data-test="ui-10-06">
    <div class="page-header">
      <div>
        <h2>限时委托 <el-tag size="small" effect="plain" type="info">UI-10-06</el-tag></h2>
        <p class="muted">委托创建 009 · 列表 029（我发出 from_id / 我受托 to_id） · 详情 043 · 撤销 053（同源承载 SM1008-1-A03/A04）</p>
      </div>
      <div class="header-actions">
        <el-button v-if="can('api.10.029')" size="small" :loading="listLoading" @click="loadList(true)">刷新委托</el-button>
        <el-button v-if="can('api.10.009')" type="primary" data-test="btn-open-create-delegation" @click="openCreate">新建限时委托</el-button>
      </div>
    </div>

    <el-alert type="info" :closable="false" show-icon class="mb12"
      title="委托生效与约束规则（服务端执行）"
      description="委托人（from_id）固定为当前登录员工本人；受托人不能是本人或链式委托人。生效时间窗到达自动进入 active（无需人工点按钮），到期自动 expired；仅 planned / active 可提前撤销（planned→revoked 走 A03，active→revoked 走同源 A04）。后端按当前时间窗派生 validity。" />

    <el-row :gutter="12">
      <el-col :span="16" :xs="24" :lg="16">
        <el-card v-if="can('api.10.029')" shadow="never" v-loading="listLoading">
          <template #header>
            <div class="card-head">
              <div class="btn-group">
                <el-radio-group v-model="viewMode" size="small" @change="() => loadList(true)">
                  <el-radio-button value="from">我发出的委托</el-radio-button>
                  <el-radio-button value="to">我受托的委托</el-radio-button>
                  <el-radio-button value="all">可见委托全部</el-radio-button>
                </el-radio-group>
              </div>
              <div class="btn-group">
                <el-select v-model="validityFilter" size="small" clearable placeholder="有效期筛选（本页）" style="width: 170px">
                  <el-option v-for="(m, k) in WF_DELEGATION_VALIDITY_META" :key="k" :label="`${m.label} ${k}`" :value="k" />
                </el-select>
                <el-select v-model="limit" size="small" style="width: 92px" @change="() => loadList(true)">
                  <el-option v-for="n in [10, 20, 50]" :key="n" :label="`${n}/页`" :value="n" />
                </el-select>
              </div>
            </div>
          </template>

          <WfErrorAlert
            v-if="listError"
            :error="listError"
            @close="listError = null"
            @refresh="loadList(true)"
            @reset-cursor="loadList(true)"
            @reset-filter="validityFilter = ''; loadList(true)"
          />

          <el-table :data="filteredRows" size="small" border row-key="id" :empty-text="viewMode === 'from' ? '您尚未发出限时委托' : viewMode === 'to' ? '暂无其他员工委托给您的记录' : '当前无可见委托记录'">
            <el-table-column label="委托人 → 受托人" min-width="160">
              <template #default="{ row }">
                <div class="small">from <code>{{ shortUuid(row.from_id) }}</code></div>
                <div class="small">to <code>{{ shortUuid(row.to_id) }}</code></div>
              </template>
            </el-table-column>
            <el-table-column label="有效期状态" width="112">
              <template #default="{ row }">
                <WfTag :label="metaOf(WF_DELEGATION_VALIDITY_META, currentValidity(row)).label" :type="metaOf(WF_DELEGATION_VALIDITY_META, currentValidity(row)).type" :code="currentValidity(row)" />
              </template>
            </el-table-column>
            <el-table-column label="有效时间窗" min-width="175">
              <template #default="{ row }">
                <div class="small">{{ formatDateTime(row.starts_at) }}</div>
                <div class="small">至 {{ formatDateTime(row.ends_at) }}</div>
                <div v-if="row.revoked_at" class="small danger">撤销于 {{ formatDateTime(row.revoked_at) }}</div>
              </template>
            </el-table-column>
            <el-table-column label="金额上限 / 范围" min-width="140">
              <template #default="{ row }">
                <div class="small">上限：{{ row.max_amount ?? '不限' }}</div>
                <div class="small muted wrap">{{ JSON.stringify(row.scope) }}</div>
              </template>
            </el-table-column>
            <el-table-column label="操作" min-width="165" fixed="right">
              <template #default="{ row }">
                <div class="btn-group">
                  <el-button v-if="can('api.10.043')" size="small" text type="primary" @click="openDetail(row)">详情 043</el-button>
                  <el-tooltip :disabled="['planned', 'active'].includes(currentValidity(row))" :content="`当前派生状态 ${currentValidity(row)} 不可撤销，仅 planned / active 可撤销`" placement="top">
                    <span>
                      <el-button
                        v-if="can('api.10.053')"
                        size="small"
                        text
                        type="danger"
                        :disabled="!['planned', 'active'].includes(currentValidity(row))"
                        data-test="btn-revoke-delegation"
                        @click="openRevoke(row)"
                      >撤销 053</el-button>
                    </span>
                  </el-tooltip>
                </div>
              </template>
            </el-table-column>
          </el-table>

          <div class="pager-bar mt8">
            <el-button size="small" :disabled="!cursorNavCanPrev(nav) || listLoading" @click="pagePrev">上一页</el-button>
            <el-button size="small" :disabled="!hasMore || !cursor || listLoading" @click="pageNext">下一页</el-button>
          </div>
        </el-card>

        <el-card v-else shadow="never" data-test="delegation-no-list-perm">
          <template #header><span>无委托列表读取权限（api.10.029）时的降级操作</span></template>
          <el-alert type="warning" :closable="false" show-icon class="mb12"
            title="当前角色未授 api.10.029（委托列表）/ api.10.043（委托详情）"
            description="为避免越权查询与后端错误包装干扰，页面不调用 029 列表。您仍可：①在右上角创建限时委托（api.10.009）；②按已知委托 UUID 撤销（api.10.053）；③您受托的待办任务会自动出现在「待办审批与决定」（014）中办理。" />
          <el-form label-position="top" size="small">
            <el-form-item label="已知委托 UUID（如他人转交告知或接口返回）">
              <div class="inline-row" style="width: 100%">
                <el-input v-model="byIdTarget" placeholder="委托 delegation UUID" />
                <el-button v-if="can('api.10.043')" :disabled="!isUuid(byIdTarget.trim())" @click="lookupById">读取详情 043</el-button>
              </div>
            </el-form-item>
            <template v-if="can('api.10.053')">
              <div class="inline-row">
                <el-input-number v-model="byIdRowVersion" :min="1" placeholder="row_version" />
                <el-select v-model="byIdValidity" style="width: 150px"><el-option label="active 生效中" value="active" /><el-option label="planned 待生效" value="planned" /></el-select>
              </div>
              <el-button class="mt12" type="danger" plain :disabled="!isUuid(byIdTarget.trim())" data-test="btn-revoke-by-id" @click="openRevoke()">按 ID 撤销委托（053）</el-button>
            </template>
          </el-form>
        </el-card>
      </el-col>

      <el-col :span="8" :xs="24" :lg="8">
        <el-card shadow="never" class="mb12">
          <template #header><span>同源路由与派生说明</span></template>
          <ul class="small muted rule-list">
            <li><strong>SM1008-1-A01 / A02</strong>：planned→active→expired 为时间派生状态，<strong>没有 HTTP 按钮</strong>，后台按时间窗口计算。</li>
            <li><strong>SM1008-1-A03 / A04</strong>：撤销统一调 <code>API-10-053</code>（URL 尾码固定 <code>sm1008-1-a03</code>，前端不拼 a04）。后端 <code>revoke_delegation</code> 读取锁定行源状态，自动将动作码写为 <code>sm1008-1-a03</code>（planned）或 <code>sm1008-1-a04</code>（active）。</li>
            <li><strong>反枚举保护</strong>：非委托人本人（且无管理宽权限）或记录不存在时，服务端返回 <code>404 10_053_HIDDEN</code>，不泄露他人委托是否存在。</li>
            <li><strong>撤销后待办联动</strong>：撤销后关联未办任务的处理由后端状态机决定；若在「待办审批」触发 <code>10_014_DELEGATE</code>，请按黄条提示清除筛选重查。</li>
          </ul>
        </el-card>
      </el-col>
    </el-row>

    <WfSmPanel :sm-ids="['SM1008-1']" />

    <!-- 新建委托弹窗 -->
    <el-dialog v-model="createVisible" title="创建限时委托（API-10-009 · api.10.009）" width="680px" :close-on-click-modal="!createSaving">
      <WfErrorAlert v-if="createError" :error="createError" @close="createError = null" @retry="() => lastCreateRetry && lastCreateRetry()" />
      <el-form label-position="top">
        <el-form-item label="委托人（固定为当前登录员工，后端忽略 body 中伪造 from_id）">
          <el-input :model-value="`${session.me?.display_name || ''}（employee_id: ${session.me?.employee_id}）`" disabled />
        </el-form-item>
        <el-form-item label="受托人员工 to_id（不可为本人）" required>
          <EmployeeSelect v-model="createForm.to_id" :exclude-ids="[String(session.me?.employee_id || '')]" placeholder="选择受托员工" />
        </el-form-item>
        <el-form-item label="委托业务范围 scope.resources（白名单多选，不允许 * 通配）" required>
          <el-select v-model="createForm.resources" multiple filterable style="width: 100%" placeholder="选择允许受托代办的业务资源">
            <el-option v-for="s in APPROVAL_RESOURCE_SPECS" :key="s.resource" :label="s.label" :value="s.resource" />
          </el-select>
          <div class="muted small">受托人办理决定（007）时，服务端还会检查该委托 scope.resources 是否包含所审实例的 resource；未包含返回 10_007_DELEGATE。</div>
        </el-form-item>
        <el-form-item label="限定部门 dept_ids（选填，逗号分隔部门 UUID）">
          <el-input v-model="createForm.deptText" placeholder="选填：限定委托适用的申请部门 UUID 列表" />
        </el-form-item>
        <el-form-item label="单笔金额上限 max_amount（十进制字符串，选填，最多两位小数）">
          <el-input v-model="createForm.max_amount" placeholder="如 50000.00（留空表示不设置金额上限）" />
        </el-form-item>
        <div class="two-col">
          <el-form-item label="开始时间 starts_at" required>
            <el-date-picker v-model="createForm.starts_at" type="datetime" value-format="YYYY-MM-DDTHH:mm:ssZ" style="width: 100%" />
          </el-form-item>
          <el-form-item label="截止时间 ends_at（须晚于开始时间）" required>
            <el-date-picker v-model="createForm.ends_at" type="datetime" value-format="YYYY-MM-DDTHH:mm:ssZ" style="width: 100%" />
          </el-form-item>
        </div>
      </el-form>
      <el-alert v-if="createPreError" type="warning" :closable="false" :title="createPreError" />
      <template #footer>
        <el-button :disabled="createSaving" @click="createVisible = false">取消</el-button>
        <el-button type="primary" :loading="createSaving" :disabled="Boolean(createPreError) || createSaving" data-test="confirm-create-delegation" @click="submitCreate">创建委托</el-button>
      </template>
    </el-dialog>

    <!-- 撤销委托弹窗（053） -->
    <el-dialog v-model="revokeVisible" title="撤销限时委托（API-10-053 · 同源承载 A03/A04）" width="580px" :close-on-click-modal="!revokeSaving">
      <WfErrorAlert v-if="revokeError" :error="revokeError" :compare-rows="revokeCompareRows.length ? revokeCompareRows : null" @close="revokeError = null" @retry="() => lastRevokeRetry && lastRevokeRetry()" @refresh="handleRevokeRefresh" @discard="revokeError = null" />
      <template v-if="revokeTarget">
        <el-descriptions :column="1" border size="small" class="mb12">
          <el-descriptions-item label="目标委托">{{ revokeTarget.label }}</el-descriptions-item>
          <el-descriptions-item label="委托 ID"><code>{{ revokeTarget.id }}</code></el-descriptions-item>
          <el-descriptions-item label="当前派生状态 / row_version">{{ revokeTarget.validity }} / {{ revokeTarget.row_version }}</el-descriptions-item>
          <el-descriptions-item label="请求路径">/api/v1/staff/actions/wf-delegation/{{ revokeTarget.id }}/sm1008-1-a03</el-descriptions-item>
        </el-descriptions>
        <el-form label-position="top">
          <el-form-item label="撤销原因 reason（1～500 字符，服务端 ReasonReq 必填并写审计）" required :error="revokeReason ? (validateReasonText(revokeReason, '撤销原因', 500) || '') : ''">
            <el-input v-model="revokeReason" type="textarea" :rows="3" maxlength="500" show-word-limit placeholder="请填写提前撤销委托的原因" data-test="revoke-reason-input" />
          </el-form-item>
        </el-form>
        <el-checkbox v-model="revokeConfirmed">本人确认撤销该委托（服务端将校验本人身份、派生状态与 row_version）</el-checkbox>
      </template>
      <template #footer>
        <el-button :disabled="revokeSaving" @click="revokeVisible = false">取消</el-button>
        <el-button type="danger" :loading="revokeSaving" :disabled="!revokeConfirmed || !revokeReason.trim() || revokeSaving" data-test="confirm-revoke-delegation" @click="submitRevoke">确认撤销</el-button>
      </template>
    </el-dialog>

    <!-- 委托详情抽屉（043） -->
    <el-drawer v-model="detailVisible" title="委托详情（API-10-043 · api.10.043）" size="46%">
      <WfErrorAlert v-if="detailError" :error="detailError" @close="detailError = null" @refresh="() => detailTargetId && openDetail({ id: detailTargetId })" />
      <div v-loading="detailLoading">
        <template v-if="detailData">
          <div class="mb12">
            <WfTag :label="metaOf(WF_DELEGATION_VALIDITY_META, String(detailData.validity || '')).label" :type="metaOf(WF_DELEGATION_VALIDITY_META, String(detailData.validity || '')).type" />
          </div>
          <el-descriptions :column="1" border size="small">
            <el-descriptions-item v-for="(val, key) in detailData" :key="String(key)" :label="String(key)">
              <span class="small wrap">{{ typeof val === 'object' ? JSON.stringify(val) : String(val ?? '—') }}</span>
            </el-descriptions-item>
          </el-descriptions>
          <div v-if="can('api.10.053') && ['planned', 'active'].includes(String(detailData.validity))" class="mt12">
            <el-button type="danger" plain @click="detailVisible = false; openRevoke(detailData || undefined)">撤销该委托（053）</el-button>
          </div>
        </template>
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
.danger { color: var(--el-color-danger); }
.wrap { word-break: break-all; white-space: normal; }
.mb12 { margin-bottom: 12px; }
.mt8 { margin-top: 8px; }
.mt12 { margin-top: 12px; }
.btn-group, .header-actions { display: flex; flex-wrap: wrap; gap: 6px; align-items: center; }
.btn-group .el-button + .el-button { margin-left: 0; }
.card-head { display: flex; justify-content: space-between; align-items: center; flex-wrap: wrap; gap: 8px; }
.pager-bar { display: flex; gap: 8px; }
.inline-row { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
.two-col { display: grid; grid-template-columns: 1fr 1fr; gap: 12px; }
.rule-list { margin: 0; padding-left: 18px; line-height: 1.7; }
</style>
