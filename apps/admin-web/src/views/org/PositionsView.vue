<script setup lang="ts">
import { computed, onMounted, reactive, ref, watch } from 'vue'
import { ElMessage } from 'element-plus'
import { orgApi } from '@/lib/api'
import type { IamRole, OrgDept, OrgPosition } from '@/types/api'
import { paginate } from '@/lib/collection'
import { formatDateTime } from '@/lib/time'
import { transitionsFor, type TransitionSpec } from '@/lib/stateMachine'
import { isUuid } from '@/lib/ids'
import { useSessionStore } from '@/stores/session'
import { confirmDiscardIfDirty } from '@/lib/dialogs'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import ErrorBanner from '@/components/ErrorBanner.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import ReasonDialog from '@/components/ReasonDialog.vue'

const session = useSessionStore()

const positions = ref<OrgPosition[]>([])
const roles = ref<IamRole[]>([])
const depts = ref<OrgDept[]>([])
const loading = ref(false)
const error = ref<unknown>(null)

const keyword = ref('')
const activeFilter = ref('')
const page = ref(1)
const pageSize = ref(20)

// 岗位角色读取接口缺口登记与本地回执缓存
const positionRolesReadUnsupported = ref(false)
const positionRolesNotice = ref('')
const knownRoleMap = reactive<Record<string, string[]>>({})
const knownSensitiveMap = reactive<Record<string, string[]>>({})

// 新建岗位
const createVisible = ref(false)
const createForm = reactive({ code: '', name: '', duty: '' })
const createInitial = ref('')
const createSubmitting = ref(false)
const createError = ref<unknown>(null)

// G05 配置抽屉
const roleDrawer = ref(false)
const currentPosition = ref<OrgPosition | null>(null)
const selectedDeptId = ref('')
const selectedRoleIds = ref<string[]>([])
const approvalId = ref('')
const roleDrawerError = ref<unknown>(null)
const roleSaving = ref(false)

// 状态流转
const transRow = ref<OrgPosition | null>(null)
const transSpec = ref<TransitionSpec | null>(null)
const transVisible = ref(false)

const filtered = computed(() => {
  const kw = keyword.value.trim().toLowerCase()
  return positions.value.filter((p) => {
    if (activeFilter.value === 'true' && !p.active) return false
    if (activeFilter.value === 'false' && p.active) return false
    if (kw && !p.code.toLowerCase().includes(kw) && !p.name.toLowerCase().includes(kw)) return false
    return true
  })
})

const pageResult = computed(() => paginate(filtered.value, page.value, pageSize.value))
watch([keyword, activeFilter], () => (page.value = 1))
watch(
  () => pageResult.value.page,
  (p) => (page.value = p),
)

const staffRoles = computed(() => roles.value.filter((r) => r.realm === 'staff' && r.active))
const roleMap = computed(() => new Map(roles.value.map((r) => [r.id, r])))

const currentConfiguredIds = computed<string[] | null>(() => {
  const pos = currentPosition.value
  if (!pos || !selectedDeptId.value) return null
  const key = `${selectedDeptId.value}:${pos.id}`
  if (knownRoleMap[key]) return knownRoleMap[key]
  return positionRolesReadUnsupported.value ? null : []
})

const currentSetKey = computed(() => [...(currentConfiguredIds.value || [])].sort().join(','))
const selectedSetKey = computed(() => [...selectedRoleIds.value].sort().join(','))
const hasRoleDiff = computed(() => selectedSetKey.value !== currentSetKey.value)

const addedRoles = computed(() => {
  const before = new Set(currentConfiguredIds.value || [])
  return selectedRoleIds.value.filter((id) => !before.has(id))
})
const removedRoles = computed(() => {
  const after = new Set(selectedRoleIds.value)
  return (currentConfiguredIds.value || []).filter((id) => !after.has(id))
})

const sensitiveRoleIds = computed(() => {
  const out = new Set<string>()
  for (const r of roles.value) {
    if (r.code === 'org_admin') out.add(r.id)
  }
  return selectedRoleIds.value.filter((id) => out.has(id))
})

const isSensitiveConfig = computed(() => sensitiveRoleIds.value.length > 0)

watch(
  selectedDeptId,
  (deptId) => {
    const pos = currentPosition.value
    if (pos && deptId) {
      selectedRoleIds.value = [...(currentConfiguredIds.value || [])]
    } else {
      selectedRoleIds.value = []
    }
  },
)

async function loadAll() {
  loading.value = true
  error.value = null
  try {
    positions.value = await orgApi.positions()
  } catch (err) {
    error.value = err
    positions.value = []
  } finally {
    loading.value = false
  }
  const [rRes, dRes] = await Promise.allSettled([orgApi.roles(), orgApi.depts()])
  roles.value = rRes.status === 'fulfilled' ? rRes.value : []
  depts.value = dRes.status === 'fulfilled' ? dRes.value : []

  try {
    const existing = await orgApi.tryListPositionRoles()
    for (const row of existing) {
      const key = `${row.dept_id}:${row.position_id}`
      const list = knownRoleMap[key] || []
      knownRoleMap[key] = [...list, String(row.role_id)]
      if (row.sensitive) {
        knownSensitiveMap[key] = [...(knownSensitiveMap[key] || []), String(row.role_id)]
      }
    }
    positionRolesReadUnsupported.value = false
    positionRolesNotice.value = ''
  } catch (err) {
    positionRolesReadUnsupported.value = true
    positionRolesNotice.value =
      '岗位角色配置列表读取接口（API-09-058 /records/org-position-role）在当前后端未开放（实测返回 404）。下方回显本会话已成功保存的配置；首次编辑某「岗位+部门」组合时请核对拟选角色后再保存。'
    void err
  }
}

onMounted(() => {
  void loadAll()
})

function openCreate() {
  Object.assign(createForm, { code: '', name: '', duty: '' })
  createInitial.value = JSON.stringify(createForm)
  createError.value = null
  createVisible.value = true
}

async function beforeCreateClose(done: () => void) {
  if (await confirmDiscardIfDirty(JSON.stringify(createForm) !== createInitial.value)) done()
}

async function submitCreate() {
  createError.value = null
  if (!createForm.code.trim() || !createForm.name.trim() || !createForm.duty.trim()) {
    createError.value = new Error('岗位编码、名称与职责均为必填项')
    return
  }
  createSubmitting.value = true
  try {
    await orgApi.createPosition({
      code: createForm.code.trim(),
      name: createForm.name.trim(),
      duty: createForm.duty.trim(),
    })
    createVisible.value = false
    ElMessage.success('岗位已创建')
    await loadAll()
  } catch (err) {
    createError.value = err
  } finally {
    createSubmitting.value = false
  }
}

function openRoleConfig(row: OrgPosition) {
  currentPosition.value = row
  selectedDeptId.value = depts.value.find((d) => d.state === 'active')?.id || ''
  selectedRoleIds.value = selectedDeptId.value ? [...(knownRoleMap[`${selectedDeptId.value}:${row.id}`] || [])] : []
  approvalId.value = ''
  roleDrawerError.value = null
  roleDrawer.value = true
}

async function submitRoleConfig() {
  roleDrawerError.value = null
  const pos = currentPosition.value
  if (!pos || !selectedDeptId.value) {
    roleDrawerError.value = new Error('请选择适用部门')
    return
  }
  if (!hasRoleDiff.value) {
    ElMessage.warning('角色集合未变更，未发起写入')
    return
  }
  if (isSensitiveConfig.value) {
    if (!isUuid(approvalId.value.trim())) {
      roleDrawerError.value = new Error('包含敏感角色（如 org_admin），须填写合法 UUID 格式的独立复核审批单号')
      return
    }
  }
  roleSaving.value = true
  try {
    const body: { dept_id: string; role_ids: string[]; approval_id?: string } = {
      dept_id: selectedDeptId.value,
      role_ids: [...selectedRoleIds.value],
    }
    if (approvalId.value.trim()) body.approval_id = approvalId.value.trim()
    const res = await orgApi.positionRoles(pos.id, pos.row_version, body)
    const key = `${body.dept_id}:${pos.id}`
    knownRoleMap[key] = [...res.role_ids]
    pos.row_version = res.row_version
    selectedRoleIds.value = [...res.role_ids]
    roleDrawer.value = false
    ElMessage({
      type: 'success',
      duration: 5000,
      message: `默认角色已保存（新版本 v${res.row_version}）${res.sensitive_ids.length ? `，含敏感角色 ${res.sensitive_ids.length} 个` : ''}；仅影响后续任职默认值，存量绑定不变。`,
    })
  } catch (err) {
    roleDrawerError.value = err
  } finally {
    roleSaving.value = false
  }
}

function openTransition(row: OrgPosition, t: TransitionSpec) {
  transRow.value = row
  transSpec.value = t
  transVisible.value = true
}

async function doTransition(payload: { reason: string }) {
  if (!transRow.value || !transSpec.value) return
  await orgApi.transition(
    'org-position',
    transRow.value.id,
    transSpec.value.code,
    transRow.value.row_version,
    { reason: payload.reason },
  )
}
</script>

<template>
  <div class="page-wrap">
    <PageHeader
      title="岗位与默认角色"
      ui-code="UI-09-02"
      description="岗位建档、启停与 G05 分部门默认角色配置；默认角色只影响后续任职"
    >
      <template #breadcrumb>组织架构与权限 / 岗位与默认角色</template>
      <template #actions>
        <el-button :loading="loading" @click="loadAll">刷新</el-button>
        <el-button v-if="session.can('API-09-004')" type="primary" data-test="create-position-btn" @click="openCreate">
          新建岗位
        </el-button>
      </template>
    </PageHeader>

    <ErrorBanner :error="error" @close="error = null" @retry="loadAll" />
    <el-alert
      v-if="positionRolesReadUnsupported"
      type="info"
      show-icon
      :closable="false"
      :title="positionRolesNotice"
      style="align-items: flex-start"
    />

    <div class="panel">
      <div class="query-bar" role="search" aria-label="岗位筛选">
        <el-input v-model="keyword" clearable placeholder="搜索岗位编码或名称" aria-label="搜索岗位编码或名称" />
        <el-select v-model="activeFilter" clearable class="small" placeholder="全部状态" aria-label="岗位状态">
          <el-option label="启用" value="true" />
          <el-option label="停用" value="false" />
        </el-select>
      </div>

      <el-table v-if="pageResult.items.length || loading" :data="pageResult.items" v-loading="loading" row-key="id">
        <el-table-column prop="code" label="岗位编码" width="140" fixed="left" />
        <el-table-column prop="name" label="岗位名称" min-width="160" show-overflow-tooltip />
        <el-table-column label="职责" min-width="220" show-overflow-tooltip>
          <template #default="{ row }">{{ row.duty || '—' }}</template>
        </el-table-column>
        <el-table-column label="状态" width="100">
          <template #default="{ row }">
            <StatusPill :value="row.active" :label="row.active ? '启用' : '停用'" />
          </template>
        </el-table-column>
        <el-table-column label="版本" width="80">
          <template #default="{ row }"><span class="mono">v{{ row.row_version }}</span></template>
        </el-table-column>
        <el-table-column label="更新时间（北京时间）" width="175">
          <template #default="{ row }">{{ formatDateTime(row.updated_at) }}</template>
        </el-table-column>
        <el-table-column label="操作" width="270" fixed="right">
          <template #default="{ row }">
            <div class="actions-row">
              <el-button v-if="session.can('API-09-085') && row.active" size="small" type="primary" plain @click="openRoleConfig(row)">
                默认角色
              </el-button>
              <el-button
                v-for="t in transitionsFor('org_position', row).filter((x) => session.can(x.apiId))"
                :key="t.code"
                size="small"
                :type="t.danger ? 'danger' : 'success'"
                plain
                @click="openTransition(row, t)"
              >
                {{ t.label }}
              </el-button>
            </div>
          </template>
        </el-table-column>
      </el-table>

      <EmptyBlock
        v-else
        :filter-empty="Boolean(keyword || activeFilter)"
        description="暂无岗位数据"
        :can-create="session.can('API-09-004') && !keyword && !activeFilter"
        create-label="新建岗位"
        @clear="keyword = ''; activeFilter = ''"
        @create="openCreate"
      />

      <div class="pager-bar">
        <el-pagination
          v-model:current-page="page"
          v-model:page-size="pageSize"
          :total="pageResult.total"
          :page-sizes="[20, 50, 100]"
          layout="total, sizes, prev, pager, next"
        />
      </div>
    </div>

    <el-drawer v-model="createVisible" title="新建岗位（API-09-004）" size="560px" :before-close="beforeCreateClose" destroy-on-close>
      <ErrorBanner :error="createError" @close="createError = null" />
      <el-form label-position="top">
        <el-form-item label="岗位编码（必填）" required>
          <el-input v-model="createForm.code" maxlength="40" placeholder="如 DEV-SENIOR" />
        </el-form-item>
        <el-form-item label="岗位名称（必填）" required>
          <el-input v-model="createForm.name" maxlength="120" placeholder="如 高级研发工程师" />
        </el-form-item>
        <el-form-item label="岗位职责（必填）" required>
          <el-input v-model="createForm.duty" type="textarea" :rows="4" maxlength="1000" show-word-limit />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button :disabled="createSubmitting" @click="beforeCreateClose(() => (createVisible = false))">取消</el-button>
        <el-button type="primary" :loading="createSubmitting" @click="submitCreate">创建岗位</el-button>
      </template>
    </el-drawer>

    <el-drawer v-model="roleDrawer" :title="`配置默认角色 · ${currentPosition?.name || ''}（G05）`" size="680px" :close-on-click-modal="false" destroy-on-close>
      <el-alert type="info" :closable="false" style="margin-bottom: 16px">
        <template #title>默认角色仅生成后续任职的授权依据</template>
        <div style="font-size: 12px">
          按「部门 + 岗位」原子替换默认角色，不影响在岗人员现有独立绑定；岗位数据版本会在保存时递增（当前 v{{ currentPosition?.row_version }}）。
        </div>
      </el-alert>

      <ErrorBanner :error="roleDrawerError" @close="roleDrawerError = null" />

      <el-form label-position="top">
        <el-form-item label="适用部门（必选，限可维护部门）" required>
          <el-select v-model="selectedDeptId" filterable placeholder="选择适用部门" style="width: 100%" data-test="g05-dept-select">
            <el-option
              v-for="d in depts.filter((x) => x.state === 'active')"
              :key="d.id"
              :label="`${d.name}（${d.code}）`"
              :value="d.id"
            />
          </el-select>
        </el-form-item>
        <el-form-item label="默认角色集合（多选；空数组保存将清空该部门下此岗位的默认角色）">
          <el-select v-model="selectedRoleIds" multiple filterable collapse-tags collapse-tags-tooltip placeholder="选择默认角色" style="width: 100%" data-test="g05-role-select">
            <el-option v-for="r in staffRoles" :key="r.id" :label="`${r.name}（${r.code}）`" :value="r.id">
              <div style="display: flex; justify-content: space-between">
                <span>{{ r.name }}（{{ r.code }}）</span>
                <span v-if="r.code === 'org_admin'" class="text-danger" style="font-size: 12px">敏感角色</span>
              </div>
            </el-option>
          </el-select>
        </el-form-item>
      </el-form>

      <div class="panel" style="background: #F7F9FD; margin-bottom: 16px">
        <div style="font-weight: 600; margin-bottom: 8px">保存前角色差异</div>
        <div style="font-size: 12px" class="muted">
          变更前：{{ currentConfiguredIds === null ? '未读取到（读取接口不可用）' : currentConfiguredIds.length ? currentConfiguredIds.map((id) => roleMap.get(id)?.name || id).join('、') : '（空）' }}
        </div>
        <div class="actions-row" style="margin-top: 8px">
          <el-tag v-for="id in addedRoles" :key="`add-${id}`" type="success" size="small">新增：{{ roleMap.get(id)?.name || id }}</el-tag>
          <el-tag v-for="id in removedRoles" :key="`rm-${id}`" type="danger" size="small">移除：{{ roleMap.get(id)?.name || id }}</el-tag>
          <span v-if="!addedRoles.length && !removedRoles.length" class="muted" style="font-size: 12px">无差异</span>
        </div>
      </div>

      <template v-if="isSensitiveConfig">
        <el-alert type="warning" show-icon :closable="false" title="包含敏感角色（如 org_admin），须独立复核" style="margin-bottom: 12px">
          <div class="mono" style="font-size: 11px; line-height: 18px">
            审批绑定要求：resource=iam_role，object_id={{ currentPosition?.id }}，action=org_position.config_roles，source_version={{ currentPosition?.row_version }}。
            提交人须为当前登录账号，复核人须为另一名有部门复核权限的在职账号，审批单一次性消费。
          </div>
        </el-alert>
        <el-form label-position="top">
          <el-form-item label="复核审批单 approval_id（必填）" required>
            <el-input v-model="approvalId" class="mono" placeholder="已通过且未消费的审批单 UUID" data-test="g05-approval" />
          </el-form-item>
        </el-form>
      </template>

      <template #footer>
        <el-button :disabled="roleSaving" @click="roleDrawer = false">取消</el-button>
        <el-tooltip :disabled="hasRoleDiff" content="角色集合与当前配置无差异，无需写入" placement="top">
          <span>
            <el-button type="primary" :loading="roleSaving" :disabled="!hasRoleDiff || !selectedDeptId" data-test="g05-save" @click="submitRoleConfig">
              保存默认角色
            </el-button>
          </span>
        </el-tooltip>
      </template>
    </el-drawer>

    <ReasonDialog
      v-model="transVisible"
      :title="transSpec?.label || '岗位状态流转'"
      :action-label="transSpec?.label || '提交'"
      :target-summary="transRow ? `${transRow.name}（${transRow.code}）` : ''"
      :impact-text="transSpec?.danger ? '停用岗位前须确保在岗任职已迁移；停用会终止该岗位带来的默认授权依据。' : '启用后将重新成为可分配岗位。'"
      :danger="Boolean(transSpec?.danger)"
      :reason-max="500"
      :submit="doTransition"
      @success="loadAll"
    />
  </div>
</template>
