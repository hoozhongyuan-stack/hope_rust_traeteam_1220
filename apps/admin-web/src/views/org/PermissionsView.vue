<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { ElMessage } from 'element-plus'
import { orgApi, settingsApi } from '@/lib/api'
import type {
  AccessCheckResult,
  CmsSite,
  FieldModes,
  IamAccount,
  IamRole,
  IamRule,
  OrgDept,
  OrgEmployee,
  ScopeKind,
  ScopeSpec,
  SysEntity,
} from '@/types/api'
import { paginate } from '@/lib/collection'
import { formatDateTime, localInputToRfc3339, parseServerTime, toLocalInputValue } from '@/lib/time'
import { SCOPE_KIND_LABELS } from '@/lib/stateMachine'
import { isUuid } from '@/lib/ids'
import { useSessionStore } from '@/stores/session'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import ErrorBanner from '@/components/ErrorBanner.vue'
import ReasonDialog from '@/components/ReasonDialog.vue'

const session = useSessionStore()

const roles = ref<IamRole[]>([])
const accounts = ref<IamAccount[]>([])
const rules = ref<IamRule[]>([])
const entities = ref<SysEntity[]>([])
const depts = ref<OrgDept[]>([])
const employees = ref<OrgEmployee[]>([])
const sites = ref<CmsSite[]>([])

const loading = ref(false)
const error = ref<unknown>(null)

const subjectKind = ref<'role' | 'account' | 'member'>('role')
const selectedRoleId = ref('')
const selectedAccountId = ref('')
const memberIdInput = ref('')

const ruleKeyword = ref('')
const rulePage = ref(1)
const matrixMode = ref<'table' | 'matrix'>('table')

// 新建规则
const ruleDrawer = ref(false)
const ruleForm = reactive({
  subject_kind: 'role' as 'role' | 'account' | 'member',
  subject_id: '',
  resource: 'org_dept',
  action: 'read',
  effect: 'allow' as 'allow' | 'deny',
  scope_kind: 'dept' as ScopeKind,
  entity_ids: [] as string[],
  dept_ids: [] as string[],
  employee_ids: [] as string[],
  site_ids: [] as string[],
  customer_ids: [] as string[],
  starts_at: '',
  ends_at: '',
  approval_id: '',
})
const fieldRows = ref<Array<{ field: string; mode: string }>>([])
const ruleError = ref<unknown>(null)
const ruleSaving = ref(false)

// 权限核验
const checkForm = reactive({ account_id: '', resource: 'org_dept', object_id: '', action: 'read' })
const checkLoading = ref(false)
const checkError = ref<unknown>(null)
const checkResult = ref<AccessCheckResult | null>(null)

const subjectId = computed(() => {
  if (subjectKind.value === 'role') return selectedRoleId.value
  if (subjectKind.value === 'account') return selectedAccountId.value
  return memberIdInput.value.trim()
})

const subjectRules = computed(() => {
  const kw = ruleKeyword.value.trim().toLowerCase()
  return rules.value.filter((r) => {
    const belong =
      subjectKind.value === 'role'
        ? r.role_id === subjectId.value
        : subjectKind.value === 'account'
          ? r.account_id === subjectId.value
          : r.member_id === subjectId.value && Boolean(subjectId.value)
    if (!belong) return false
    if (kw && !`${r.resource} ${r.action} ${r.scope_kind}`.toLowerCase().includes(kw)) return false
    return true
  })
})
const rulePageResult = computed(() => paginate(subjectRules.value, rulePage.value, 20))

const matrixData = computed(() => {
  const resources = Array.from(new Set(subjectRules.value.map((r) => r.resource))).sort()
  const actions = Array.from(new Set(subjectRules.value.map((r) => r.action))).sort()
  const cells: Record<string, Record<string, { allow: number; deny: number }>> = {}
  for (const res of resources) {
    cells[res] = {}
    for (const act of actions) {
      const matched = subjectRules.value.filter((r) => r.resource === res && r.action === act)
      cells[res]![act] = {
        allow: matched.filter((m) => m.effect === 'allow').length,
        deny: matched.filter((m) => m.effect === 'deny').length,
      }
    }
  }
  return { resources, actions, cells }
})

const ownPermSummary = computed(() => {
  const groups = new Map<string, string[]>()
  for (const p of session.me?.permissions || []) {
    if (!groups.has(p.resource)) groups.set(p.resource, [])
    groups.get(p.resource)!.push(p.action)
  }
  return Array.from(groups.entries()).map(([resource, actions]) => ({ resource, actions: actions.join('、') }))
})

const subjectRowVersion = computed(() => {
  if (ruleForm.subject_kind === 'role') {
    return roles.value.find((r) => r.id === ruleForm.subject_id)?.row_version
  }
  if (ruleForm.subject_kind === 'account') {
    return accounts.value.find((a) => a.id === ruleForm.subject_id)?.row_version
  }
  return undefined
})

const sensitiveRuleReasons = computed(() => {
  const reasons: string[] = []
  if (['*', 'iam_member', 'sys_audit'].includes(ruleForm.resource.trim())) reasons.push('资源为通配符、客户成员或审计数据')
  if (ruleForm.effect === 'deny') reasons.push('显式禁止（deny）规则')
  if (fieldRows.value.some((f) => f.field.trim() && f.mode === 'full')) reasons.push('包含字段明文（full）放开')
  return reasons
})

const ruleApprovalRequired = computed(() => sensitiveRuleReasons.value.length > 0)

const ruleFormErrorText = computed(() => {
  if (!ruleForm.subject_id) return '请选择授权对象'
  if (!ruleForm.resource.trim()) return '请填写资源标识'
  if (!ruleForm.action.trim()) return '请填写动作'
  if (ruleForm.ends_at && ruleForm.starts_at && ruleForm.ends_at <= ruleForm.starts_at) {
    return '截止时间必须晚于生效时间'
  }
  if (ruleForm.effect === 'deny' && ['self', 'self_and_collab', 'self_and_subordinates', 'dept'].includes(ruleForm.scope_kind)) {
    // 后端 check_rule_grant 对 deny 的范围同样校验，界面不武断禁用合法组合，仅提示优先语义
    return ''
  }
  return ''
})

async function loadBase() {
  loading.value = true
  error.value = null
  try {
    rules.value = await orgApi.rules()
  } catch (err) {
    error.value = err
    rules.value = []
  } finally {
    loading.value = false
  }
  const [r, a, e, d, emp, s] = await Promise.allSettled([
    orgApi.roles(),
    orgApi.accounts(),
    settingsApi.entities(),
    orgApi.depts(),
    orgApi.employees(),
    settingsApi.sites(),
  ])
  roles.value = r.status === 'fulfilled' ? r.value : []
  accounts.value = a.status === 'fulfilled' ? a.value : []
  entities.value = e.status === 'fulfilled' ? e.value : []
  depts.value = d.status === 'fulfilled' ? d.value : []
  employees.value = emp.status === 'fulfilled' ? emp.value : []
  sites.value = s.status === 'fulfilled' ? s.value : []

  if (!selectedRoleId.value && roles.value.length) selectedRoleId.value = roles.value[0]!.id
  if (!selectedAccountId.value && accounts.value.length) {
    selectedAccountId.value = accounts.value[0]!.id
    checkForm.account_id = accounts.value[0]!.id
  }
}

onMounted(() => {
  void loadBase()
})

function openCreateRule() {
  ruleForm.subject_kind = subjectKind.value
  ruleForm.subject_id = subjectId.value
  ruleForm.resource = 'org_dept'
  ruleForm.action = 'read'
  ruleForm.effect = 'allow'
  ruleForm.scope_kind = 'dept'
  ruleForm.entity_ids = []
  ruleForm.dept_ids = []
  ruleForm.employee_ids = []
  ruleForm.site_ids = []
  ruleForm.customer_ids = []
  ruleForm.starts_at = toLocalInputValue(new Date())
  ruleForm.ends_at = ''
  ruleForm.approval_id = ''
  fieldRows.value = []
  ruleError.value = null
  ruleDrawer.value = true
}

async function submitRule() {
  ruleError.value = null
  if (ruleFormErrorText.value) {
    ruleError.value = new Error(ruleFormErrorText.value)
    return
  }
  if (ruleForm.subject_kind === 'member' && !isUuid(ruleForm.subject_id.trim())) {
    ruleError.value = new Error('成员 subject_id 必须为合法 UUID')
    return
  }
  const fields = fieldRows.value.map((r) => r.field.trim()).filter(Boolean)
  if (fields.length !== new Set(fields).size) {
    ruleError.value = new Error('字段策略中存在重复字段名，请合并后再提交')
    return
  }
  if (ruleApprovalRequired.value) {
    if (!isUuid(ruleForm.approval_id.trim())) {
      ruleError.value = new Error('敏感授权规则须填写合法 UUID 格式的复核审批单号')
      return
    }
  } else if (ruleForm.approval_id.trim() && !isUuid(ruleForm.approval_id.trim())) {
    ruleError.value = new Error('审批单号须为合法 UUID')
    return
  }

  const fieldModes: FieldModes = {
    fields,
    modes: fieldRows.value.filter((r) => r.field.trim()).map((r) => r.mode),
  }
  const scopeSpec: ScopeSpec = {
    entity_ids: [...ruleForm.entity_ids],
    dept_ids: [...ruleForm.dept_ids],
    employee_ids: [...ruleForm.employee_ids],
    site_ids: [...ruleForm.site_ids],
    customer_ids: [...ruleForm.customer_ids],
  }

  ruleSaving.value = true
  try {
    await orgApi.createRule(
      {
        subject_kind: ruleForm.subject_kind,
        subject_id: ruleForm.subject_id.trim(),
        resource: ruleForm.resource.trim(),
        action: ruleForm.action.trim(),
        effect: ruleForm.effect,
        scope_kind: ruleForm.scope_kind,
        scope_spec: scopeSpec,
        field_modes: fieldModes,
        starts_at: localInputToRfc3339(ruleForm.starts_at),
        ends_at: ruleForm.ends_at ? localInputToRfc3339(ruleForm.ends_at) : null,
        approval_id: ruleForm.approval_id.trim() || undefined,
      },
      subjectRowVersion.value,
    )
    ruleDrawer.value = false
    ElMessage.success('授权规则已建立并即时刷新服务端权限缓存')
    await loadBase()
  } catch (err) {
    ruleError.value = err
  } finally {
    ruleSaving.value = false
  }
}

async function runAccessCheck() {
  checkError.value = null
  checkResult.value = null
  if (!isUuid(checkForm.account_id.trim()) || !isUuid(checkForm.object_id.trim()) || !checkForm.resource.trim() || !checkForm.action.trim()) {
    checkError.value = new Error('account_id 与目标记录 object_id 须为合法 UUID，resource 与 action 不能为空')
    return
  }
  checkLoading.value = true
  try {
    checkResult.value = await orgApi.accessCheck({
      account_id: checkForm.account_id.trim(),
      resource: checkForm.resource.trim(),
      object_id: checkForm.object_id.trim(),
      action: checkForm.action.trim(),
    })
  } catch (err) {
    checkError.value = err
  } finally {
    checkLoading.value = false
  }
}

function ruleTimeState(r: IamRule): { label: string; value: string } {
  const now = Date.now()
  const start = parseServerTime(r.starts_at)?.getTime() ?? 0
  const end = r.ends_at ? parseServerTime(r.ends_at)?.getTime() ?? Infinity : Infinity
  if (start > now) return { label: '未生效', value: 'scheduled' }
  if (end <= now) return { label: '已失效', value: 'expired' }
  return { label: '生效中', value: 'active' }
}

function fieldModesSummary(fm: Partial<FieldModes> | undefined): string {
  const fields = fm?.fields || []
  const modes = fm?.modes || []
  if (!fields.length) return '未声明（敏感字段默认掩码）'
  return fields.map((f, i) => `${f}:${modes[i] || 'masked'}`).join('，')
}
</script>

<template>
  <div class="page-wrap">
    <PageHeader
      title="权限矩阵与实际核验"
      ui-code="UI-09-15"
      description="授权规则、数据范围与字段策略展示；记录级核验只给出判定依据，不扩大权限"
    >
      <template #breadcrumb>组织架构与权限 / 权限矩阵与实际核验</template>
      <template #actions>
        <el-button :loading="loading" @click="loadBase">刷新规则</el-button>
        <el-button v-if="session.can('API-09-021')" type="primary" data-test="open-rule-btn" @click="openCreateRule">增设授权规则</el-button>
      </template>
    </PageHeader>

    <ErrorBanner :error="error" @close="error = null" @retry="loadBase" />

    <div class="perm-layout">
      <!-- 左：授权对象 -->
      <div class="page-wrap">
        <div class="panel">
          <div class="panel-title">授权对象</div>
          <el-radio-group v-model="subjectKind" size="small" style="margin-bottom: 12px">
            <el-radio-button value="role">角色</el-radio-button>
            <el-radio-button value="account">账号</el-radio-button>
            <el-radio-button value="member">成员</el-radio-button>
          </el-radio-group>

          <el-select v-if="subjectKind === 'role'" v-model="selectedRoleId" filterable placeholder="选择角色" style="width: 100%">
            <el-option v-for="r in roles" :key="r.id" :label="`${r.name}（${r.code}）`" :value="r.id" />
          </el-select>
          <el-select v-else-if="subjectKind === 'account'" v-model="selectedAccountId" filterable placeholder="选择账号" style="width: 100%">
            <el-option v-for="a in accounts" :key="a.id" :label="`${a.login}（${a.realm === 'staff' ? '员工' : '客户'}）`" :value="a.id" />
          </el-select>
          <div v-else>
            <el-input v-model="memberIdInput" class="mono" placeholder="输入成员 member_id UUID" />
            <div class="muted" style="font-size: 11px; margin-top: 6px">已知边界 B1-R13：员工对 iam_member 列表当前默认被拒，成员维度需直接输入 UUID 匹配规则。</div>
          </div>

          <div class="muted" style="font-size: 12px; margin-top: 12px">
            当前对象规则数：{{ subjectRules.length }}。角色配置规则不等于对任意对象的实际生效结果，请结合右侧「记录级核验」确认。
          </div>
        </div>

        <div class="panel">
          <div class="panel-title">本人已获权限点摘要</div>
          <p class="muted" style="font-size: 12px">来自 GET /auth/me（仅用于界面展示，服务端执行时仍逐对象复核）。共 {{ session.me?.permissions.length || 0 }} 项。</p>
          <el-collapse>
            <el-collapse-item v-for="g in ownPermSummary" :key="g.resource" :title="`${g.resource}（${g.actions.split('、').length}）`" :name="g.resource">
              <div class="mono" style="font-size: 12px; line-height: 20px">{{ g.actions }}</div>
            </el-collapse-item>
          </el-collapse>
          <div v-if="!ownPermSummary.length" class="muted" style="font-size: 12px">当前无目录内权限点</div>
        </div>
      </div>

      <!-- 中：规则矩阵 -->
      <div class="panel">
        <div class="panel-title">
          <span>功能与字段授权规则</span>
          <el-radio-group v-model="matrixMode" size="small">
            <el-radio-button value="table">规则明细</el-radio-button>
            <el-radio-button value="matrix">矩阵视图</el-radio-button>
          </el-radio-group>
        </div>

        <div class="query-bar">
          <el-input v-model="ruleKeyword" clearable placeholder="筛选资源 / 操作 / 范围" style="width: 260px" />
        </div>

        <template v-if="matrixMode === 'table'">
          <el-table v-if="rulePageResult.items.length || loading" :data="rulePageResult.items" v-loading="loading" size="small">
            <el-table-column label="资源" width="115" fixed="left">
              <template #default="{ row }"><span class="mono">{{ row.resource }}</span></template>
            </el-table-column>
            <el-table-column label="操作" width="125" show-overflow-tooltip>
              <template #default="{ row }"><span class="mono">{{ row.action }}</span></template>
            </el-table-column>
            <el-table-column label="效果" width="90">
              <template #default="{ row }">
                <StatusPill :value="row.effect === 'allow' ? 'active' : 'disabled'" :label="row.effect === 'allow' ? '允许' : '禁止'" />
              </template>
            </el-table-column>
            <el-table-column label="数据范围" width="150">
              <template #default="{ row }">
                <div>{{ SCOPE_KIND_LABELS[row.scope_kind] || row.scope_kind }}</div>
                <div class="mono muted" style="font-size: 11px">
                  {{ [
                    row.scope_spec?.entity_ids?.length ? `主体${row.scope_spec.entity_ids.length}` : '',
                    row.scope_spec?.dept_ids?.length ? `部门${row.scope_spec.dept_ids.length}` : '',
                    row.scope_spec?.employee_ids?.length ? `员工${row.scope_spec.employee_ids.length}` : '',
                    row.scope_spec?.site_ids?.length ? `站点${row.scope_spec.site_ids.length}` : '',
                  ].filter(Boolean).join(' ') || '无附加 ID 限定' }}
                </div>
              </template>
            </el-table-column>
            <el-table-column label="字段策略" min-width="170" show-overflow-tooltip>
              <template #default="{ row }"><span style="font-size: 12px">{{ fieldModesSummary(row.field_modes) }}</span></template>
            </el-table-column>
            <el-table-column label="有效期状态" width="105">
              <template #default="{ row }">
                <StatusPill :value="ruleTimeState(row).value" :label="ruleTimeState(row).label" />
              </template>
            </el-table-column>
            <el-table-column label="授权来源 / 审批" width="150">
              <template #default="{ row }">
                <div style="font-size: 12px">{{ row.role_id ? '角色规则' : row.account_id ? '账号直授' : '成员规则' }}</div>
                <div class="mono muted" style="font-size: 11px">{{ row.approval_id ? '审批 ' + row.approval_id.slice(0, 8) : '无复核单号' }}</div>
              </template>
            </el-table-column>
          </el-table>
          <el-empty v-else description="该授权对象当前筛选下无规则（未授默认拒绝）" :image-size="64" />
          <div class="pager-bar">
            <el-pagination v-model:current-page="rulePage" :page-size="20" :total="rulePageResult.total" layout="total, prev, pager, next" />
          </div>
        </template>

        <div v-else style="overflow-x: auto">
          <table class="perm-matrix-table" aria-label="资源操作权限矩阵">
            <thead>
              <tr>
                <th scope="col">资源 \ 操作</th>
                <th v-for="act in matrixData.actions" :key="act" scope="col"><span class="mono">{{ act }}</span></th>
              </tr>
            </thead>
            <tbody>
              <tr v-for="res in matrixData.resources" :key="res">
                <th scope="row"><span class="mono">{{ res }}</span></th>
                <td v-for="act in matrixData.actions" :key="act">
                  <span
                    v-if="matrixData.cells[res]?.[act] && (matrixData.cells[res]![act].allow || matrixData.cells[res]![act].deny)"
                    class="matrix-cell"
                    :class="{ 'is-deny': matrixData.cells[res]![act].deny > 0 }"
                    :aria-label="`${res} ${act}：允许规则 ${matrixData.cells[res]![act].allow} 条，禁止规则 ${matrixData.cells[res]![act].deny} 条`"
                  >
                    {{ matrixData.cells[res]![act].deny ? (matrixData.cells[res]![act].allow ? '含禁止（优先）' : '禁止') : '允许' }}
                  </span>
                  <span v-else class="muted" aria-label="未授权">—</span>
                </td>
              </tr>
            </tbody>
          </table>
          <div class="muted" style="font-size: 12px; margin-top: 8px">矩阵按规则数量汇总；命中同一目标的显式禁止（deny）优先于允许，数据范围仍按单条规则独立判定，不跨规则拼接。</div>
        </div>
      </div>

      <!-- 右：记录级实际核验 -->
      <div class="panel">
        <div class="panel-title">记录级实际核验</div>
        <template v-if="session.can('API-09-022')">
          <p class="muted" style="font-size: 12px">API-09-022：按目标账号当前有效任职、绑定与规则对指定对象计算实际判定，不返回目标正文。</p>
          <ErrorBanner :error="checkError" @close="checkError = null" />
          <el-form label-position="top" @submit.prevent="runAccessCheck">
            <el-form-item label="被核验账号 account_id" required>
              <el-select v-model="checkForm.account_id" filterable allow-create default-first-option placeholder="选择或输入账号 UUID" style="width: 100%">
                <el-option v-for="a in accounts" :key="a.id" :label="`${a.login}（${a.id.slice(0, 8)}…）`" :value="a.id" />
              </el-select>
            </el-form-item>
            <el-form-item label="资源类型 resource" required>
              <el-select v-model="checkForm.resource" filterable allow-create default-first-option style="width: 100%">
                <el-option v-for="r in ['org_dept', 'org_employee', 'iam_account', 'iam_role', 'sys_entity', 'sys_setting', 'cms_site']" :key="r" :label="r" :value="r" />
              </el-select>
            </el-form-item>
            <el-form-item label="目标记录 UUID object_id" required>
              <el-input v-model="checkForm.object_id" class="mono" placeholder="粘贴一条已知记录主键 id" />
            </el-form-item>
            <el-form-item label="操作 action" required>
              <el-input v-model="checkForm.action" maxlength="48" placeholder="如 read、update、create、list" />
            </el-form-item>
            <el-button type="primary" style="width: 100%" :loading="checkLoading" data-test="run-access-check" @click="runAccessCheck">
              {{ checkLoading ? '核验中…' : '核验实际权限' }}
            </el-button>
          </el-form>

          <div v-if="checkResult" class="check-result" data-test="access-check-result">
            <div style="display: flex; justify-content: space-between; align-items: center; margin-bottom: 10px">
              <strong>核验结果</strong>
              <StatusPill :value="checkResult.allowed ? 'active' : 'disabled'" :label="checkResult.allowed ? '允许（allow）' : '拒绝（deny）'" />
            </div>
            <div style="font-size: 12px; margin-bottom: 8px">判定说明：<span class="mono">{{ checkResult.reason }}</span></div>

            <div v-if="checkResult.deny_matched?.length" style="margin-bottom: 10px">
              <div class="text-danger" style="font-size: 12px; font-weight: 600">命中显式禁止规则（优先）：</div>
              <div v-for="id in checkResult.deny_matched" :key="`d-${id}`" class="mono muted" style="font-size: 11px">{{ id }}</div>
            </div>
            <div v-if="checkResult.matched?.length" style="margin-bottom: 10px">
              <div style="color: #116341; font-size: 12px; font-weight: 600">命中允许规则：</div>
              <div v-for="id in checkResult.matched" :key="`m-${id}`" class="mono muted" style="font-size: 11px">{{ id }}</div>
            </div>

            <div class="panel" style="padding: 10px; background: #F7F9FD">
              <div style="font-size: 12px; font-weight: 600; margin-bottom: 6px">字段模式判定结果（服务端返回 fields / modes）</div>
              <template v-if="checkResult.fields?.fields?.length">
                <div v-for="(f, idx) in checkResult.fields.fields" :key="f" style="font-size: 12px">
                  <span class="mono">{{ f }}</span> → {{ checkResult.fields.modes[idx] === 'full' ? '明文（full）' : checkResult.fields.modes[idx] === 'hidden' ? '隐藏（hidden）' : '掩码（masked）' }}
                </div>
              </template>
              <div v-else class="muted" style="font-size: 12px">未指定额外字段策略（敏感字段按默认掩码处理）</div>
            </div>
          </div>
        </template>
        <el-empty v-else description="当前账号无实际权限核验权限（API-09-022），核验入口不开放" :image-size="64" />
      </div>
    </div>

    <!-- 增设授权规则抽屉 -->
    <el-drawer v-model="ruleDrawer" title="增设授权规则（API-09-021）" size="720px" :close-on-click-modal="false" destroy-on-close>
      <el-alert type="info" :closable="false" style="margin-bottom: 16px" title="授权单位四要素：主体 + 资源/操作 + 数据范围 + 字段策略（含有效期）">
        <div style="font-size: 12px; margin-top: 4px">每条规则独立判定，禁止把某角色的操作权与另一角色的数据范围拼接。授权人只能授予自身可管理及可转授的范围（09_021_RULE_SCOPE）。</div>
      </el-alert>

      <ErrorBanner :error="ruleError" @close="ruleError = null" />

      <el-form label-position="top">
        <div style="display: grid; grid-template-columns: 1fr 1fr; gap: 12px">
          <el-form-item label="主体类型 subject_kind" required>
            <el-select v-model="ruleForm.subject_kind" @change="ruleForm.subject_id = ''">
              <el-option label="角色（role）" value="role" />
              <el-option label="账号直授（account）" value="account" />
              <el-option label="客户成员（member）" value="member" />
            </el-select>
          </el-form-item>
          <el-form-item label="主体标识 subject_id" required>
            <el-select v-if="ruleForm.subject_kind === 'role'" v-model="ruleForm.subject_id" filterable style="width: 100%">
              <el-option v-for="r in roles" :key="r.id" :label="`${r.name}（${r.code}）`" :value="r.id" />
            </el-select>
            <el-select v-else-if="ruleForm.subject_kind === 'account'" v-model="ruleForm.subject_id" filterable style="width: 100%">
              <el-option v-for="a in accounts" :key="a.id" :label="`${a.login}（${a.id.slice(0, 8)}…）`" :value="a.id" />
            </el-select>
            <el-input v-else v-model="ruleForm.subject_id" class="mono" placeholder="成员 member_id UUID" />
          </el-form-item>
          <el-form-item label="资源 resource（1~60 字符）" required>
            <el-select v-model="ruleForm.resource" filterable allow-create default-first-option style="width: 100%">
              <el-option v-for="r in ['org_dept', 'org_position', 'org_employee', 'iam_account', 'iam_role', 'iam_binding', 'iam_rule', 'sys_entity', 'sys_setting', 'sys_calendar', 'sys_dict_item', 'cms_site', '*']" :key="r" :label="r" :value="r" />
            </el-select>
          </el-form-item>
          <el-form-item label="操作 action（如 read/list/update/create/*）" required>
            <el-input v-model="ruleForm.action" maxlength="48" />
          </el-form-item>
          <el-form-item label="授权效果 effect">
            <el-radio-group v-model="ruleForm.effect">
              <el-radio value="allow">允许（allow）</el-radio>
              <el-radio value="deny">显式禁止（deny，优先）</el-radio>
            </el-radio-group>
          </el-form-item>
          <el-form-item label="数据范围 scope_kind" required>
            <el-select v-model="ruleForm.scope_kind" style="width: 100%">
              <el-option v-for="(label, key) in SCOPE_KIND_LABELS" :key="key" :label="label" :value="key" />
            </el-select>
          </el-form-item>
        </div>

        <el-divider content-position="left">范围明细 scope_spec（按所选范围类型填写对应集合）</el-divider>
        <div style="display: grid; grid-template-columns: 1fr 1fr; gap: 12px">
          <el-form-item label="主体范围 entity_ids">
            <el-select v-model="ruleForm.entity_ids" multiple filterable style="width: 100%">
              <el-option v-for="e in entities" :key="e.id" :label="e.name" :value="e.id" />
            </el-select>
          </el-form-item>
          <el-form-item label="部门范围 dept_ids">
            <el-select v-model="ruleForm.dept_ids" multiple filterable style="width: 100%">
              <el-option v-for="d in depts" :key="d.id" :label="d.name" :value="d.id" />
            </el-select>
          </el-form-item>
          <el-form-item label="员工范围 employee_ids">
            <el-select v-model="ruleForm.employee_ids" multiple filterable style="width: 100%">
              <el-option v-for="e in employees" :key="e.id" :label="e.name" :value="e.id" />
            </el-select>
          </el-form-item>
          <el-form-item label="站点范围 site_ids">
            <el-select v-model="ruleForm.site_ids" multiple filterable style="width: 100%">
              <el-option v-for="s in sites" :key="s.id" :label="s.name" :value="s.id" />
            </el-select>
          </el-form-item>
        </div>

        <el-divider content-position="left">字段模式 field_modes</el-divider>
        <div v-for="(row, idx) in fieldRows" :key="idx" style="display: grid; grid-template-columns: 1fr 160px 80px; gap: 8px; margin-bottom: 8px; align-items: center">
          <el-input v-model="row.field" placeholder="字段名，如 phone / email / legal_no" />
          <el-select v-model="row.mode">
            <el-option label="明文 full（需审批）" value="full" />
            <el-option label="掩码 masked" value="masked" />
            <el-option label="隐藏 hidden" value="hidden" />
          </el-select>
          <el-button link type="danger" @click="fieldRows.splice(idx, 1)">移除</el-button>
        </div>
        <el-button size="small" plain @click="fieldRows.push({ field: '', mode: 'masked' })">+ 添加字段策略</el-button>
        <div class="muted" style="font-size: 12px; margin: 6px 0 16px">
          未列出的敏感字段由服务端默认掩码；modes 契约值仅允许 full / masked / hidden（已登记与页面文档「可见/编辑/导出」描述的差异）。
        </div>

        <div style="display: grid; grid-template-columns: 1fr 1fr; gap: 12px">
          <el-form-item label="生效时间 starts_at" required>
            <el-input v-model="ruleForm.starts_at" type="datetime-local" />
          </el-form-item>
          <el-form-item label="截止时间 ends_at（可选）">
            <el-input v-model="ruleForm.ends_at" type="datetime-local" />
          </el-form-item>
        </div>

        <template v-if="ruleApprovalRequired">
          <el-alert type="warning" show-icon :closable="false" style="margin-bottom: 12px" title="本规则属于敏感变更，必须提供独立复核审批单">
            <div class="mono" style="font-size: 11px; line-height: 18px; margin-top: 4px">
              触发原因：{{ sensitiveRuleReasons.join('；') }}<br />
              审批绑定：resource=iam_rule，object_id={{ ruleForm.subject_id || '（先选主体）' }}，action=iam_rule.create，source_version={{ subjectRowVersion || 1 }}。<br />
              注意：审批单绑定 source_version，主体在原版本之后若再被修改，需重新送审。
            </div>
          </el-alert>
          <el-form-item label="复核审批单 approval_id（必填）" required>
            <el-input v-model="ruleForm.approval_id" class="mono" placeholder="已通过且未消费的审批单 UUID" data-test="rule-approval-id" />
          </el-form-item>
        </template>
      </el-form>

      <template #footer>
        <el-button :disabled="ruleSaving" @click="ruleDrawer = false">取消</el-button>
        <el-button type="primary" :loading="ruleSaving" :disabled="Boolean(ruleFormErrorText)" data-test="submit-rule" @click="submitRule">
          提交授权规则
        </el-button>
      </template>
    </el-drawer>
  </div>
</template>

<style scoped>
.perm-layout {
  display: grid;
  grid-template-columns: 270px minmax(0, 1fr) 350px;
  gap: 16px;
  align-items: start;
}

.perm-matrix-table {
  border-collapse: collapse;
  width: 100%;
  font-size: 12px;
}

.perm-matrix-table th,
.perm-matrix-table td {
  border: 1px solid var(--color-border);
  padding: 8px 10px;
  text-align: left;
  white-space: nowrap;
}

.perm-matrix-table thead th {
  background: #F7F9FD;
  position: sticky;
  top: 0;
}

.perm-matrix-table tbody th {
  background: #FAFBFD;
}

.matrix-cell {
  display: inline-block;
  padding: 2px 8px;
  border-radius: 4px;
  background: #E2F7ED;
  color: #116341;
  font-weight: 500;
}

.matrix-cell.is-deny {
  background: #FFECEF;
  color: #A32032;
}

.check-result {
  margin-top: 16px;
  border-top: 2px solid var(--color-border);
  padding-top: 16px;
}

@media (max-width: 1439px) {
  .perm-layout {
    grid-template-columns: 250px minmax(0, 1fr);
  }
  .perm-layout > :last-child {
    grid-column: 2;
  }
}

@media (max-width: 991px) {
  .perm-layout {
    grid-template-columns: minmax(0, 1fr);
  }
  .perm-layout > :last-child {
    grid-column: auto;
  }
}
</style>
