<script setup lang="ts">
import { computed, onMounted, reactive, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { ElMessage } from 'element-plus'
import { orgApi, sessionApi } from '@/lib/api'
import type {
  IamAccount,
  IamBinding,
  IamRole,
  OrgAssignment,
  OrgEmployee,
  SessionDevice,
} from '@/types/api'
import { paginate } from '@/lib/collection'
import { formatDateTime, localInputToRfc3339, parseServerTime, toLocalInputValue } from '@/lib/time'
import { isUuid } from '@/lib/ids'
import { useSessionStore } from '@/stores/session'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import ErrorBanner from '@/components/ErrorBanner.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import ReasonDialog from '@/components/ReasonDialog.vue'

const route = useRoute()
const router = useRouter()
const session = useSessionStore()

const accounts = ref<IamAccount[]>([])
const employees = ref<OrgEmployee[]>([])
const roles = ref<IamRole[]>([])
const bindings = ref<IamBinding[]>([])
const assignments = ref<OrgAssignment[]>([])
const devices = ref<SessionDevice[]>([])

const loading = ref(false)
const devicesLoading = ref(false)
const error = ref<unknown>(null)
const devicesError = ref<unknown>(null)

const keyword = ref('')
const realmFilter = ref('')
const stateFilter = ref('')
const page = ref(1)
const pageSize = ref(20)

const drawerVisible = ref(false)
const selectedId = ref('')

// 密码重置 / 停用 / 重开结果提示
const resetResult = ref<{ login: string; expires_at: string } | null>(null)
const disableResult = ref<{ login: string; revoked: number; state: string } | null>(null)
const reopenNotice = ref('')
const resetDialog = ref(false)
const disableDialog = ref(false)
const reopenDialog = ref(false)
const resetTarget = ref<IamAccount | null>(null)

// 授予角色
const bindForm = reactive({
  role_id: '',
  assignment_id: '',
  member_id: '',
  starts_at: '',
  ends_at: '',
  approval_id: '',
})
const bindError = ref<unknown>(null)
const bindSaving = ref(false)

// 设备强退
const deviceTarget = ref<SessionDevice | null>(null)
const deviceDialog = ref(false)

const empMap = computed(() => new Map(employees.value.map((e) => [e.id, `${e.name}（${e.staff_no}）`])))
const roleMap = computed(() => new Map(roles.value.map((r) => [r.id, r])))
const selectedAccount = computed(() => accounts.value.find((a) => a.id === selectedId.value) || null)

const filtered = computed(() => {
  const kw = keyword.value.trim().toLowerCase()
  return accounts.value.filter((a) => {
    if (realmFilter.value && a.realm !== realmFilter.value) return false
    if (stateFilter.value && a.state !== stateFilter.value) return false
    if (kw && !a.login.toLowerCase().includes(kw)) return false
    return true
  })
})

const pageResult = computed(() => paginate(filtered.value, page.value, pageSize.value))
watch([keyword, realmFilter, stateFilter], () => (page.value = 1))
watch(
  () => pageResult.value.page,
  (p) => (page.value = p),
)

const accountBindings = computed(() =>
  selectedAccount.value ? bindings.value.filter((b) => b.account_id === selectedAccount.value!.id) : [],
)

const accountAssignments = computed(() =>
  selectedAccount.value?.employee_id
    ? assignments.value.filter((a) => a.employee_id === selectedAccount.value!.employee_id)
    : [],
)

const chosenRole = computed(() => (bindForm.role_id ? roleMap.value.get(bindForm.role_id) || null : null))
const roleIsSensitive = computed(() => chosenRole.value?.code === 'org_admin')

const bindValidationMsg = computed(() => {
  if (!bindForm.role_id) return ''
  if (!bindForm.starts_at) return '请选择绑定生效时间'
  const startMs = parseServerTime(localInputToRfc3339(bindForm.starts_at))?.getTime() ?? 0
  const endMs = bindForm.ends_at ? parseServerTime(localInputToRfc3339(bindForm.ends_at))?.getTime() ?? 0 : null
  if (endMs !== null && endMs <= startMs) return '截止时间必须晚于开始时间'
  if (bindForm.assignment_id) {
    const a = assignments.value.find((x) => x.id === bindForm.assignment_id)
    if (a) {
      const aStart = parseServerTime(a.starts_at)?.getTime() ?? 0
      const aEnd = a.ends_at ? parseServerTime(a.ends_at)?.getTime() ?? 0 : null
      if (startMs < aStart || (aEnd !== null && (endMs === null || endMs > aEnd))) {
        return '绑定时间窗必须落在所选任职的有效期内（左闭右开）'
      }
    }
  }
  return ''
})

const approvalBindingHint = computed(() => {
  if (!selectedAccount.value) return ''
  return `审批绑定：resource=iam_binding，object_id=${selectedAccount.value.id}，action=iam_account.binding，source_version=${selectedAccount.value.row_version}；applicant=当前操作人，decided_by=其他在职有复核范围员工，一次性消费。`
})

async function loadAll() {
  loading.value = true
  error.value = null
  try {
    accounts.value = await orgApi.accounts()
  } catch (err) {
    error.value = err
    accounts.value = []
  } finally {
    loading.value = false
  }
  const [e, r, b, a] = await Promise.allSettled([
    orgApi.employees(),
    orgApi.roles(),
    orgApi.bindings(),
    orgApi.assignments(),
  ])
  employees.value = e.status === 'fulfilled' ? e.value : []
  roles.value = r.status === 'fulfilled' ? r.value : []
  bindings.value = b.status === 'fulfilled' ? b.value : []
  assignments.value = a.status === 'fulfilled' ? a.value : []

  const qAccount = typeof route.query.account_id === 'string' ? route.query.account_id : ''
  if (qAccount && accounts.value.some((x) => x.id === qAccount)) {
    openAccount(accounts.value.find((x) => x.id === qAccount)!)
  }
}

onMounted(() => {
  void loadAll()
})

async function loadDevices(accountId?: string) {
  devicesLoading.value = true
  devicesError.value = null
  try {
    devices.value = await sessionApi.list(accountId)
  } catch (err) {
    devicesError.value = err
    devices.value = []
  } finally {
    devicesLoading.value = false
  }
}

function openAccount(row: IamAccount) {
  selectedId.value = row.id
  resetResult.value = null
  disableResult.value = null
  reopenNotice.value = ''
  bindError.value = null
  Object.assign(bindForm, {
    role_id: '',
    assignment_id: '',
    member_id: '',
    starts_at: toLocalInputValue(new Date()),
    ends_at: '',
    approval_id: '',
  })
  drawerVisible.value = true
  void loadDevices(row.id)
}

async function refreshAfterAccountChange() {
  await loadAll()
  if (selectedId.value) await loadDevices(selectedId.value)
}

async function doReset(payload: { reason: string }) {
  if (!resetTarget.value) return
  const target = resetTarget.value
  const res = await orgApi.resetAccount(target.id, target.row_version, payload.reason)
  resetResult.value = { login: target.login, expires_at: res.expires_at }
}

function openReset(row: IamAccount) {
  resetTarget.value = row
  resetDialog.value = true
}

async function doDisable(payload: { reason: string; approval_id?: string }) {
  if (!resetTarget.value) return
  const target = resetTarget.value
  const res = await orgApi.disableAccount(target.id, target.row_version, payload)
  disableResult.value = { login: target.login, revoked: res.revoked ?? 0, state: res.state }
  drawerVisible.value = true
}

function openDisable(row: IamAccount) {
  resetTarget.value = row
  disableDialog.value = true
}

async function doReopen(payload: { reason: string }) {
  if (!resetTarget.value) return
  const target = resetTarget.value
  const out = await orgApi.transition(
    'iam-account',
    target.id,
    'SM0909-1-A07',
    target.row_version,
    { reason: payload.reason },
  )
  reopenNotice.value = `账号 ${target.login} 已重开为待激活（版本 v${out.row_version}），新的限时激活凭据已通过带外渠道投递。请通知员工本人在激活页自行设置密码。`
  await refreshAfterAccountChange()
}

function openReopen(row: IamAccount) {
  resetTarget.value = row
  reopenDialog.value = true
}

async function submitBinding() {
  const acc = selectedAccount.value
  if (!acc) return
  bindError.value = null
  if (bindValidationMsg.value) {
    bindError.value = new Error(bindValidationMsg.value)
    return
  }
  if (roleIsSensitive.value && !isUuid(bindForm.approval_id.trim())) {
    bindError.value = new Error('授予敏感角色 org_admin 必须填写合法 UUID 格式的复核审批单号')
    return
  }
  if (bindForm.approval_id.trim() && !isUuid(bindForm.approval_id.trim())) {
    bindError.value = new Error('审批单号须为合法 UUID 格式')
    return
  }
  bindSaving.value = true
  try {
    await orgApi.createBinding(acc.id, acc.row_version, {
      role_id: bindForm.role_id,
      assignment_id: bindForm.assignment_id || undefined,
      member_id: bindForm.member_id.trim() || undefined,
      starts_at: localInputToRfc3339(bindForm.starts_at),
      ends_at: bindForm.ends_at ? localInputToRfc3339(bindForm.ends_at) : undefined,
      approval_id: bindForm.approval_id.trim() || undefined,
    })
    bindForm.role_id = ''
    bindForm.assignment_id = ''
    bindForm.approval_id = ''
    ElMessage.success('角色授权已绑定；已写权限事件与审计')
    await refreshAfterAccountChange()
  } catch (err) {
    bindError.value = err
  } finally {
    bindSaving.value = false
  }
}

async function doRevokeDevice(payload: { reason: string }) {
  const dev = deviceTarget.value
  if (!dev) return
  await sessionApi.revoke(dev.id, dev.row_version, payload.reason)
  await loadDevices(selectedId.value || undefined)
  if (dev.current) {
    session.clearLocalSession()
    await router.push('/login')
  } else {
    ElMessage.success('目标设备会话已注销')
  }
}
</script>

<template>
  <div class="page-wrap">
    <PageHeader
      title="账号处置与设备退出"
      ui-code="UI-09-04"
      description="G06 在线设备会话枚举与强退；重置仅投递限时凭据，管理员不能代设密码"
    >
      <template #breadcrumb>组织架构与权限 / 账号处置与设备退出</template>
      <template #actions>
        <el-button :loading="loading" @click="loadAll">刷新账号</el-button>
      </template>
    </PageHeader>

    <el-alert type="warning" show-icon :closable="false" style="align-items: flex-start">
      <template #title>最后管理员保护与账号安全规则</template>
      <div style="font-size: 12px; margin-top: 4px">
        系统强制保留至少一名可登录的有效管理员。停用最后一个管理员账号（09_027_LAST_ADMIN）或停用其唯一管理员角色会被服务端拒绝并写入拒绝审计。密码重置与账号重开均只发带外凭据；停用/锁定/密码变更会递增 auth_epoch 撤销旧会话，解锁不恢复已撤销权限。
      </div>
    </el-alert>

    <ErrorBanner :error="error" @close="error = null" @retry="loadAll" />

    <div class="panel">
      <div class="query-bar" role="search" aria-label="账号筛选">
        <el-input v-model="keyword" clearable placeholder="搜索登录名" aria-label="搜索登录名" />
        <el-select v-model="realmFilter" clearable class="small" placeholder="全部身份域">
          <el-option label="员工域" value="staff" />
          <el-option label="客户域" value="customer" />
        </el-select>
        <el-select v-model="stateFilter" clearable class="small" placeholder="全部账号状态">
          <el-option label="待激活" value="pending" />
          <el-option label="正常" value="active" />
          <el-option label="锁定" value="locked" />
          <el-option label="停用" value="disabled" />
        </el-select>
      </div>

      <el-table v-if="pageResult.items.length || loading" :data="pageResult.items" v-loading="loading" row-key="id">
        <el-table-column prop="login" label="登录名" min-width="140" fixed="left" show-overflow-tooltip />
        <el-table-column label="所属员工/身份域" min-width="170">
          <template #default="{ row }">
            {{ row.employee_id ? empMap.get(row.employee_id) || row.employee_id : row.realm === 'customer' ? '客户域账号' : '—' }}
          </template>
        </el-table-column>
        <el-table-column label="状态" width="100">
          <template #default="{ row }"><StatusPill :value="row.state" context="iam_account" /></template>
        </el-table-column>
        <el-table-column label="MFA" width="70">
          <template #default="{ row }">{{ row.mfa_required ? '强制' : '未强制' }}</template>
        </el-table-column>
        <el-table-column prop="failed" label="失败次数" width="90" />
        <el-table-column label="锁定截止" width="165">
          <template #default="{ row }">{{ row.locked_until ? formatDateTime(row.locked_until) : '—' }}</template>
        </el-table-column>
        <el-table-column label="操作" width="150" fixed="right">
          <template #default="{ row }">
            <el-button size="small" type="primary" link data-test="open-account-detail" @click="openAccount(row)">详情与处置</el-button>
          </template>
        </el-table-column>
      </el-table>

      <EmptyBlock
        v-else
        :filter-empty="Boolean(keyword || realmFilter || stateFilter)"
        description="暂无可见登录账号"
        @clear="keyword = ''; realmFilter = ''; stateFilter = ''"
      />

      <div class="pager-bar">
        <el-pagination v-model:current-page="page" v-model:page-size="pageSize" :total="pageResult.total" :page-sizes="[20, 50, 100]" layout="total, sizes, prev, pager, next" />
      </div>
    </div>

    <el-drawer v-model="drawerVisible" :title="selectedAccount ? `账号处置 · ${selectedAccount.login}` : '账号处置'" size="720px">
      <template v-if="selectedAccount">
        <el-descriptions :column="2" border style="margin-bottom: 16px">
          <el-descriptions-item label="登录名">{{ selectedAccount.login }}</el-descriptions-item>
          <el-descriptions-item label="身份域">{{ selectedAccount.realm === 'staff' ? '员工' : '客户' }}</el-descriptions-item>
          <el-descriptions-item label="账号状态"><StatusPill :value="selectedAccount.state" context="iam_account" /></el-descriptions-item>
          <el-descriptions-item label="当前版本"><span class="mono">v{{ selectedAccount.row_version }}</span></el-descriptions-item>
          <el-descriptions-item label="连续失败次数">{{ selectedAccount.failed }}</el-descriptions-item>
          <el-descriptions-item label="强制 MFA">{{ selectedAccount.mfa_required ? '是' : '否' }}</el-descriptions-item>
          <el-descriptions-item label="锁定截止">{{ selectedAccount.locked_until ? formatDateTime(selectedAccount.locked_until) : '—' }}</el-descriptions-item>
          <el-descriptions-item label="权限代次">epoch {{ selectedAccount.auth_epoch }}</el-descriptions-item>
        </el-descriptions>

        <div class="actions-row" style="margin-bottom: 16px">
          <el-button
            v-if="session.can('API-09-011') && selectedAccount.state !== 'disabled'"
            type="primary"
            plain
            data-test="reset-account-btn"
            @click="openReset(selectedAccount)"
          >
            发起密码重置
          </el-button>
          <el-button
            v-if="session.can('API-09-027') && selectedAccount.state !== 'disabled'"
            type="danger"
            plain
            data-test="disable-account-btn"
            @click="openDisable(selectedAccount)"
          >
            停用账号
          </el-button>
          <el-button
            v-if="session.can('API-09-051') && selectedAccount.state === 'disabled'"
            type="success"
            plain
            @click="openReopen(selectedAccount)"
          >
            重开账号（重新发激活凭据）
          </el-button>
        </div>

        <el-alert v-if="resetResult" type="success" :closable="true" show-icon style="margin-bottom: 16px" @close="resetResult = null">
          <template #title>重置凭据已通过带外渠道投递给账号本人</template>
          <div>
            账号 {{ resetResult.login }} 的限时重置凭据有效期至 <strong>{{ formatDateTime(resetResult.expires_at) }}</strong>。
            请通知员工本人前往「激活与密码重置」页自行设置新密码；管理员无法查看该凭据，也不能代设密码。
          </div>
          <router-link to="/activate" target="_blank" style="display: inline-block; margin-top: 6px">打开员工自助设置页（新窗口） →</router-link>
        </el-alert>

        <el-alert v-if="disableResult" type="warning" :closable="true" show-icon style="margin-bottom: 16px" @close="disableResult = null">
          <template #title>账号 {{ disableResult.login }} 已停用</template>
          <div>状态：{{ disableResult.state }}；本次撤销 {{ disableResult.revoked }} 个有效会话。若需恢复，可执行「重开账号」重新签发激活凭据。</div>
        </el-alert>

        <el-alert v-if="reopenNotice" type="info" :closable="true" :title="reopenNotice" style="margin-bottom: 16px" @close="reopenNotice = ''" />

        <el-divider content-position="left">在线设备会话（G06 / API-09-086）</el-divider>
        <ErrorBanner :error="devicesError" @close="devicesError = null" />
        <div class="actions-row" style="margin-bottom: 8px">
          <el-button size="small" :loading="devicesLoading" @click="loadDevices(selectedAccount.id)">刷新在线设备</el-button>
          <span class="muted" style="font-size: 12px">仅展示未撤销、未过期且代次匹配的会话，不返回任何令牌</span>
        </div>
        <el-table :data="devices" size="small" v-loading="devicesLoading">
          <el-table-column label="设备标识" min-width="180" show-overflow-tooltip>
            <template #default="{ row }">{{ row.device || '（未记录设备摘要）' }}</template>
          </el-table-column>
          <el-table-column label="最近活动" width="165">
            <template #default="{ row }">{{ formatDateTime(row.last_seen_at) }}</template>
          </el-table-column>
          <el-table-column label="到期时间" width="165">
            <template #default="{ row }">{{ formatDateTime(row.expires_at) }}</template>
          </el-table-column>
          <el-table-column label="操作" width="115" fixed="right">
            <template #default="{ row }">
              <el-button size="small" type="danger" link @click="deviceTarget = row; deviceDialog = true">强制退出</el-button>
            </template>
          </el-table-column>
        </el-table>
        <el-empty v-if="!devices.length && !devicesLoading" description="该账号当前无有效在线会话" :image-size="56" />

        <el-divider content-position="left">角色绑定与限时授权</el-divider>
        <el-table :data="accountBindings" size="small" style="margin-bottom: 16px">
          <el-table-column label="角色" min-width="150">
            <template #default="{ row }">{{ roleMap.get(row.role_id)?.name || row.role_id }}</template>
          </el-table-column>
          <el-table-column label="绑定依据" min-width="140">
            <template #default="{ row }">
              <span class="mono" style="font-size: 11px">
                {{ row.assignment_id ? `任职 ${row.assignment_id.slice(0, 8)}…` : row.member_id ? `成员 ${row.member_id.slice(0, 8)}…` : '账号级绑定' }}
              </span>
            </template>
          </el-table-column>
          <el-table-column label="有效期" min-width="180">
            <template #default="{ row }">
              <div style="font-size: 12px">{{ formatDateTime(row.starts_at) }}</div>
              <div class="muted" style="font-size: 12px">至 {{ row.ends_at ? formatDateTime(row.ends_at) : '未设截止' }}</div>
            </template>
          </el-table-column>
          <el-table-column label="状态" width="95">
            <template #default="{ row }">
              <StatusPill :value="row.revoked_at ? 'disabled' : 'active'" :label="row.revoked_at ? '已撤销' : '有效'" />
            </template>
          </el-table-column>
        </el-table>

        <div v-if="session.can('API-09-020') && selectedAccount.state !== 'disabled'" class="panel" style="background: #F7F9FD; padding: 16px">
          <div style="font-weight: 600; margin-bottom: 12px">授予角色（API-09-020，校验账号版本 v{{ selectedAccount.row_version }}）</div>
          <ErrorBanner :error="bindError" @close="bindError = null" />
          <el-form label-position="top">
            <div style="display: grid; grid-template-columns: 1fr 1fr; gap: 12px">
              <el-form-item :label="`选择角色（限 ${selectedAccount.realm === 'staff' ? '员工域' : '客户域'}且启用）`" required>
                <el-select v-model="bindForm.role_id" filterable placeholder="选择角色" style="width: 100%">
                  <el-option
                    v-for="r in roles.filter((x) => x.realm === selectedAccount?.realm && x.active)"
                    :key="r.id"
                    :label="`${r.name}（${r.code}）`"
                    :value="r.id"
                  />
                </el-select>
              </el-form-item>
              <el-form-item v-if="selectedAccount.realm === 'staff'" label="关联任职（可选，绑定时间窗须在任职内）">
                <el-select v-model="bindForm.assignment_id" clearable placeholder="不指定则按账号绑定" style="width: 100%">
                  <el-option
                    v-for="a in accountAssignments"
                    :key="a.id"
                    :label="`任职 ${a.id.slice(0, 8)}…（${a.starts_at.slice(0, 10)} 起）`"
                    :value="a.id"
                  />
                </el-select>
              </el-form-item>
              <el-form-item v-else label="企业成员 member_id（客户角色建议填写）">
                <el-input v-model="bindForm.member_id" class="mono" placeholder="成员关系 UUID（可选）" />
              </el-form-item>
              <el-form-item label="生效时间" required>
                <el-input v-model="bindForm.starts_at" type="datetime-local" />
              </el-form-item>
              <el-form-item label="失效时间（限时授权选填）">
                <el-input v-model="bindForm.ends_at" type="datetime-local" />
              </el-form-item>
            </div>
            <el-form-item :label="roleIsSensitive ? '复核审批单 approval_id（敏感角色必填）' : '复核审批单 approval_id（敏感授权时必填）'">
              <el-input v-model="bindForm.approval_id" class="mono" placeholder="已通过且未消费的复核审批单 UUID" />
              <div class="mono muted" style="font-size: 11px; line-height: 18px; margin-top: 4px">{{ approvalBindingHint }}</div>
            </el-form-item>
          </el-form>
          <div v-if="bindValidationMsg" class="text-danger" style="font-size: 12px; margin-bottom: 8px">{{ bindValidationMsg }}</div>
          <el-button type="primary" :loading="bindSaving" :disabled="Boolean(bindValidationMsg)" @click="submitBinding">授予角色</el-button>
        </div>
      </template>
    </el-drawer>

    <ReasonDialog
      v-model="resetDialog"
      title="发起密码重置"
      action-label="发送重置凭据"
      :target-summary="resetTarget ? `${resetTarget.login}（账号版本 v${resetTarget.row_version}）` : ''"
      impact-text="系统将向员工带外投递 1 小时有效的重置凭据并写审计；管理员不会取得凭据明文，也不能代替员工输入新密码。重置成功后员工旧会话失效。"
      :submit="doReset"
      @success="drawerVisible = true"
    />

    <ReasonDialog
      v-model="disableDialog"
      title="停用账号（危险操作）"
      action-label="确认停用并撤销会话"
      :target-summary="resetTarget ? `${resetTarget.login}（${empMap.get(resetTarget.employee_id || '') || '独立账号'}）` : ''"
      impact-text="停用后账号立即不可登录、已签发会话全部撤销并递增 auth_epoch。系统将执行最后管理员保护，若目标是最后一个有效管理员，本次操作会被拒绝且不生效。"
      danger
      :reason-max="500"
      show-approval
      :approval-required="false"
      approval-hint="批量停用或企业规则要求事前批准时填写复核单 UUID；单个常规停用可不填。"
      :submit="doDisable"
      @success="drawerVisible = true"
    />

    <ReasonDialog
      v-model="reopenDialog"
      title="重开停用账号（SM0909-1-A07）"
      action-label="确认重开并投递激活凭据"
      :target-summary="resetTarget ? `${resetTarget.login}（停用 → 待激活）` : ''"
      impact-text="重开后账号进入待激活状态并重新投递一次性激活凭据，需员工本人自行设置新密码后方可正常登录。"
      :submit="doReopen"
      @success="drawerVisible = true"
    />

    <ReasonDialog
      v-model="deviceDialog"
      title="强制退出指定设备会话"
      action-label="确认强制退出"
      :target-summary="deviceTarget ? `${deviceTarget.device || '设备'}（${deviceTarget.id}）` : ''"
      impact-text="会话撤销后立即失效（即使持有原 Cookie 访问也会返回 401）。此操作只作用于所选会话，不影响该账号其他设备。"
      danger
      :submit="doRevokeDevice"
    />
  </div>
</template>
