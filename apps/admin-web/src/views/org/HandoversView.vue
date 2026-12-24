<script setup lang="ts">
import { computed, onMounted, reactive, ref, watch } from 'vue'
import { ElMessage } from 'element-plus'
import { orgApi } from '@/lib/api'
import type { OrgEmployee, OrgHandover, OrgHandoverItem } from '@/types/api'
import { isUuid } from '@/lib/ids'
import { paginate } from '@/lib/collection'
import { formatDateTime, localInputToRfc3339, toLocalInputValue } from '@/lib/time'
import { transitionsFor, type TransitionSpec } from '@/lib/stateMachine'
import { useSessionStore } from '@/stores/session'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import ErrorBanner from '@/components/ErrorBanner.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import ReasonDialog from '@/components/ReasonDialog.vue'

const session = useSessionStore()

const handovers = ref<OrgHandover[]>([])
const items = ref<OrgHandoverItem[]>([])
const employees = ref<OrgEmployee[]>([])
const loading = ref(false)
const error = ref<unknown>(null)

const employeeFilter = ref('')
const stateFilter = ref('')
const page = ref(1)
const selectedHandoverId = ref('')

// 创建交接单
const createVisible = ref(false)
const createForm = reactive({
  employee_id: '',
  kind: 'transfer' as 'transfer' | 'leave' | 'vacation',
  starts_at: '',
  owner_id: '',
})
interface DraftItem {
  resource: string
  object_id: string
  receiver_id: string
}
const draftItems = ref<DraftItem[]>([])
const createError = ref<unknown>(null)
const createSaving = ref(false)

// 交接单流转
const transTarget = ref<OrgHandover | null>(null)
const transSpec = ref<TransitionSpec | null>(null)
const transVisible = ref(false)

// 明细操作
const itemActionTarget = ref<OrgHandoverItem | null>(null)
const acceptDialogVisible = ref(false)
const reassignDialogVisible = ref(false)
const reassignReceiver = ref('')

const empMap = computed(() => new Map(employees.value.map((e) => [e.id, `${e.name}（${e.staff_no}）`])))

const filteredHandovers = computed(() =>
  handovers.value.filter((h) => {
    if (employeeFilter.value && h.employee_id !== employeeFilter.value) return false
    if (stateFilter.value && h.state !== stateFilter.value) return false
    return true
  }),
)
const pageResult = computed(() => paginate(filteredHandovers.value, page.value, 20))
watch([employeeFilter, stateFilter], () => (page.value = 1))
watch(
  () => pageResult.value.page,
  (p) => (page.value = p),
)

const selectedHandover = computed(() => handovers.value.find((h) => h.id === selectedHandoverId.value) || null)
const selectedItems = computed(() =>
  selectedHandover.value ? items.value.filter((i) => i.handover_id === selectedHandover.value!.id) : [],
)
const unfinishedCount = computed(() => selectedItems.value.filter((i) => i.state !== 'accepted').length)

function handoverTransitionDisabled(t: TransitionSpec): string {
  if (t.code === 'SM0907-1-A02' && unfinishedCount.value > 0) {
    return `仍有 ${unfinishedCount.value} 项明细未接收或为异常，须全部确认接收后才能办结（09_047_GUARD）`
  }
  return ''
}

async function loadAll() {
  loading.value = true
  error.value = null
  try {
    handovers.value = await orgApi.handovers()
  } catch (err) {
    error.value = err
    handovers.value = []
  } finally {
    loading.value = false
  }
  const [it, e] = await Promise.allSettled([orgApi.handoverItems(), orgApi.employees()])
  items.value = it.status === 'fulfilled' ? it.value : []
  employees.value = e.status === 'fulfilled' ? e.value : []
}

onMounted(() => {
  void loadAll()
})

function kindLabel(kind: string): string {
  return kind === 'transfer' ? '调岗/兼岗结束' : kind === 'leave' ? '离职交接' : kind === 'vacation' ? '休假交接' : kind
}

function openCreate() {
  Object.assign(createForm, {
    employee_id: employeeFilter.value || '',
    kind: 'transfer',
    starts_at: toLocalInputValue(new Date()),
    owner_id: '',
  })
  draftItems.value = [{ resource: 'crm_customer', object_id: '', receiver_id: '' }]
  createError.value = null
  createVisible.value = true
}

async function submitCreate() {
  createError.value = null
  if (!createForm.employee_id || !createForm.starts_at) {
    createError.value = new Error('请选择移交员工并填写生效时间')
    return
  }
  for (let i = 0; i < draftItems.value.length; i += 1) {
    const item = draftItems.value[i]!
    if (!item.resource.trim() || !isUuid(item.object_id.trim())) {
      createError.value = new Error(`第 ${i + 1} 行明细须填写业务对象类型且 object_id 为合法 UUID`)
      return
    }
    if (item.receiver_id && !isUuid(item.receiver_id)) {
      createError.value = new Error(`第 ${i + 1} 行接收人 employee_id 格式不正确`)
      return
    }
  }
  createSaving.value = true
  try {
    const res = await orgApi.createHandover({
      employee_id: createForm.employee_id,
      kind: createForm.kind,
      starts_at: localInputToRfc3339(createForm.starts_at),
      owner_id: createForm.owner_id || undefined,
      items: draftItems.value.map((d) => ({
        resource: d.resource.trim(),
        object_id: d.object_id.trim(),
        receiver_id: d.receiver_id || undefined,
      })),
    })
    createVisible.value = false
    selectedHandoverId.value = res.handover_id
    ElMessage.success('交接单草稿与交接明细已创建，确认清单后可执行「发起交接」')
    await loadAll()
  } catch (err) {
    createError.value = err
  } finally {
    createSaving.value = false
  }
}

function openTransition(row: OrgHandover, t: TransitionSpec) {
  transTarget.value = row
  transSpec.value = t
  transVisible.value = true
}

async function doTransition(payload: { reason: string }) {
  if (!transTarget.value || !transSpec.value) return
  await orgApi.transition(
    'org-handover',
    transTarget.value.id,
    transSpec.value.code,
    transTarget.value.row_version,
    { reason: payload.reason },
  )
}

function openItemAction(item: OrgHandoverItem, mode: 'accept' | 'reassign') {
  itemActionTarget.value = item
  reassignReceiver.value = item.receiver_id || ''
  if (mode === 'reassign') reassignDialogVisible.value = true
  else acceptDialogVisible.value = true
}

async function doAcceptItem(payload: { reason: string }) {
  const item = itemActionTarget.value
  if (!item) return
  await orgApi.transitionHandoverItem(item.id, item.row_version, 'sm0908-1-a01', { reason: payload.reason })
}

async function doReassignItem(payload: { reason: string }) {
  const item = itemActionTarget.value
  if (!item) return
  if (!reassignReceiver.value || !isUuid(reassignReceiver.value)) {
    throw new Error('请选择有效的新接收人员工')
  }
  await orgApi.transitionHandoverItem(item.id, item.row_version, 'sm0908-1-a03', {
    reason: payload.reason,
    receiver_id: reassignReceiver.value,
  })
}
</script>

<template>
  <div class="page-wrap">
    <PageHeader
      title="调岗离职交接"
      ui-code="UI-09-16"
      description="交接单与分业务交接明细；未交事项保留跟踪，离职停权不推迟"
    >
      <template #breadcrumb>组织架构与权限 / 调岗离职交接</template>
      <template #actions>
        <el-button :loading="loading" @click="loadAll">刷新</el-button>
        <el-button v-if="session.can('API-09-023')" type="primary" data-test="create-handover-btn" @click="openCreate">发起岗位交接</el-button>
      </template>
    </PageHeader>

    <ErrorBanner :error="error" @close="error = null" @retry="loadAll" />

    <el-alert type="info" :closable="false" show-icon style="align-items: flex-start">
      <template #title>交接范围与 B1 边界说明</template>
      <div style="font-size: 12px; line-height: 20px; margin-top: 4px">
        1. 交接明细在创建交接单时按清单登记；B1 后端不在状态动作 SM0907-1-A01 自动抓取跨模块业务清单（与页面设计描述差异已登记）。<br />
        2. 指定交接人独立接口（API-09-024 <span class="mono">POST /staff/handover-items/{id}/assign</span>）在 B1 未实现：请在创建明细时指定接收人；异常状态（failed）明细可执行「异常重派」（SM0908-1-A03）。<br />
        3. 交接明细状态编码以服务端为准：pending（待接收）、accepted（已接收）、failed（界面显示为「异常」）。
      </div>
    </el-alert>

    <div class="panel">
      <div class="query-bar">
        <el-select v-model="employeeFilter" clearable filterable placeholder="按移交员工筛选" style="width: 240px">
          <el-option v-for="e in employees" :key="e.id" :label="`${e.name}（${e.staff_no}）`" :value="e.id" />
        </el-select>
        <el-select v-model="stateFilter" clearable placeholder="全部交接状态" style="width: 160px">
          <el-option label="草稿" value="draft" />
          <el-option label="办理中" value="processing" />
          <el-option label="已完成" value="done" />
        </el-select>
      </div>

      <el-table v-if="pageResult.items.length || loading" :data="pageResult.items" v-loading="loading" highlight-current-row row-key="id" @row-click="(r: OrgHandover) => (selectedHandoverId = r.id)">
        <el-table-column label="移交人" min-width="140">
          <template #default="{ row }">{{ empMap.get(row.employee_id) || row.employee_id }}</template>
        </el-table-column>
        <el-table-column label="类型" width="120">
          <template #default="{ row }">{{ kindLabel(row.kind) }}</template>
        </el-table-column>
        <el-table-column label="办理人" min-width="130">
          <template #default="{ row }">{{ empMap.get(row.owner_id) || row.owner_id }}</template>
        </el-table-column>
        <el-table-column label="生效时间" width="170">
          <template #default="{ row }">{{ formatDateTime(row.starts_at) }}</template>
        </el-table-column>
        <el-table-column label="状态" width="100">
          <template #default="{ row }"><StatusPill :value="row.state" /></template>
        </el-table-column>
        <el-table-column label="未交项" width="80">
          <template #default="{ row }">
            {{ items.filter((i) => i.handover_id === row.id && i.state !== 'accepted').length }}
          </template>
        </el-table-column>
        <el-table-column label="操作" width="200" fixed="right">
          <template #default="{ row }">
            <div class="actions-row">
              <el-button size="small" link type="primary" @click.stop="selectedHandoverId = row.id">明细</el-button>
              <template v-for="t in transitionsFor('org_handover', row).filter((x) => session.can(x.apiId))" :key="t.code">
                <el-tooltip v-if="row.id === selectedHandoverId && handoverTransitionDisabled(t)" :content="handoverTransitionDisabled(t)" placement="top">
                  <span><el-button size="small" link disabled>{{ t.label }}</el-button></span>
                </el-tooltip>
                <el-button v-else size="small" :type="t.danger ? 'danger' : 'primary'" link @click.stop="openTransition(row, t)">
                  {{ t.label }}
                </el-button>
              </template>
            </div>
          </template>
        </el-table-column>
      </el-table>

      <EmptyBlock
        v-else
        :filter-empty="Boolean(employeeFilter || stateFilter)"
        description="暂无交接单"
        :can-create="session.can('API-09-023') && !employeeFilter && !stateFilter"
        create-label="发起岗位交接"
        @clear="employeeFilter = ''; stateFilter = ''"
        @create="openCreate"
      />

      <div class="pager-bar">
        <el-pagination v-model:current-page="page" :page-size="20" :total="pageResult.total" layout="total, prev, pager, next" />
      </div>
    </div>

    <div class="panel">
      <div class="panel-title">
        <span>分业务交接清单{{ selectedHandover ? ` · ${empMap.get(selectedHandover.employee_id) || ''}（${kindLabel(selectedHandover.kind)}）` : '' }}</span>
        <StatusPill v-if="selectedHandover" :value="selectedHandover.state" />
      </div>
      <template v-if="selectedHandover">
        <el-alert
          v-if="unfinishedCount > 0"
          type="warning"
          :closable="false"
          :title="`当前仍有 ${unfinishedCount} 项明细未完成接收，不能办结交接单（SM0907-1-A02 受服务端前置条件保护）`"
          style="margin-bottom: 12px"
        />
        <el-table :data="selectedItems" size="small">
          <el-table-column prop="resource" label="业务对象类型" width="140" />
          <el-table-column label="原单 object_id" min-width="200">
            <template #default="{ row }"><span class="mono">{{ row.object_id }}</span></template>
          </el-table-column>
          <el-table-column label="接收人" min-width="140">
            <template #default="{ row }">{{ row.receiver_id ? empMap.get(row.receiver_id) || row.receiver_id : '未指定' }}</template>
          </el-table-column>
          <el-table-column label="状态" width="100">
            <template #default="{ row }"><StatusPill :value="row.state" context="org_handover_item" /></template>
          </el-table-column>
          <el-table-column label="操作" width="210" fixed="right">
            <template #default="{ row }">
              <div class="actions-row">
                <el-tooltip v-if="row.state === 'pending' && !row.receiver_id" content="未指定接收人，无法确认接收（09_048_GUARD）" placement="top">
                  <span><el-button size="small" disabled>接收</el-button></span>
                </el-tooltip>
                <el-button
                  v-else-if="row.state === 'pending' && session.can('API-09-048')"
                  size="small"
                  type="primary"
                  plain
                  @click="openItemAction(row, 'accept')"
                >
                  确认接收
                </el-button>
                <el-button
                  v-if="row.state === 'failed' && session.can('API-09-049')"
                  size="small"
                  type="warning"
                  plain
                  @click="openItemAction(row, 'reassign')"
                >
                  异常重派
                </el-button>
              </div>
            </template>
          </el-table-column>
        </el-table>
        <el-empty v-if="!selectedItems.length" description="该交接单暂无明细记录" :image-size="56" />
      </template>
      <el-empty v-else description="点击上方交接单查看交接明细" :image-size="64" />
    </div>

    <el-drawer v-model="createVisible" title="发起岗位交接（API-09-023）" size="720px" :close-on-click-modal="false" destroy-on-close>
      <ErrorBanner :error="createError" @close="createError = null" />
      <el-form label-position="top">
        <div style="display: grid; grid-template-columns: 1fr 1fr; gap: 12px">
          <el-form-item label="移交员工（在职或休假）" required>
            <el-select v-model="createForm.employee_id" filterable style="width: 100%">
              <el-option v-for="e in employees.filter((x) => x.state === 'active' || x.state === 'leave')" :key="e.id" :label="`${e.name}（${e.staff_no}）`" :value="e.id" />
            </el-select>
          </el-form-item>
          <el-form-item label="交接类型 kind" required>
            <el-select v-model="createForm.kind" style="width: 100%">
              <el-option label="调岗 / 兼岗结束（transfer）" value="transfer" />
              <el-option label="离职交接（leave）" value="leave" />
              <el-option label="休假交接（vacation）" value="vacation" />
            </el-select>
          </el-form-item>
          <el-form-item label="生效时间 starts_at" required>
            <el-input v-model="createForm.starts_at" type="datetime-local" />
          </el-form-item>
          <el-form-item label="交接办理人 owner_id（默认移交人本人）">
            <el-select v-model="createForm.owner_id" clearable filterable style="width: 100%">
              <el-option v-for="e in employees.filter((x) => x.state === 'active')" :key="e.id" :label="e.name" :value="e.id" />
            </el-select>
          </el-form-item>
        </div>
      </el-form>

      <el-divider content-position="left">待交接明细（在创建时登记清单与接收人）</el-divider>
      <div v-for="(row, idx) in draftItems" :key="idx" class="panel" style="padding: 12px; margin-bottom: 12px; background: #F7F9FD">
        <div style="display: flex; justify-content: space-between; margin-bottom: 8px">
          <strong>明细 #{{ idx + 1 }}</strong>
          <el-button link type="danger" :disabled="draftItems.length === 1" @click="draftItems.splice(idx, 1)">移除本行</el-button>
        </div>
        <div style="display: grid; grid-template-columns: 1fr 1.4fr 1.2fr; gap: 8px">
          <el-input v-model="row.resource" placeholder="资源类型，如 crm_customer" />
          <el-input v-model="row.object_id" class="mono" placeholder="业务对象 UUID object_id" />
          <el-select v-model="row.receiver_id" clearable filterable placeholder="接收人员工（建议选）">
            <el-option v-for="e in employees.filter((x) => x.state === 'active' || x.state === 'leave')" :key="e.id" :label="e.name" :value="e.id" />
          </el-select>
        </div>
      </div>
      <el-button size="small" plain @click="draftItems.push({ resource: '', object_id: '', receiver_id: '' })">+ 添加交接明细行</el-button>
      <div class="muted" style="font-size: 12px; margin-top: 12px">创建后为草稿状态；确认清单后需执行「发起交接」（SM0907-1-A01）进入办理中，全部接收后执行「办结交接」。</div>

      <template #footer>
        <el-button :disabled="createSaving" @click="createVisible = false">取消</el-button>
        <el-button type="primary" :loading="createSaving" @click="submitCreate">创建交接单草稿</el-button>
      </template>
    </el-drawer>

    <ReasonDialog
      v-model="transVisible"
      :title="transSpec?.label || '交接单流转'"
      :target-summary="transTarget ? `${empMap.get(transTarget.employee_id) || ''} · ${kindLabel(transTarget.kind)}` : ''"
      impact-text="状态变更写入不可篡改审计；办结要求全部交接明细均已确认接收。"
      :danger="Boolean(transSpec?.danger)"
      :reason-max="500"
      :submit="doTransition"
      @success="loadAll"
    />

    <ReasonDialog
      v-model="acceptDialogVisible"
      title="确认接收交接明细"
      action-label="确认接收"
      :target-summary="itemActionTarget ? `${itemActionTarget.resource} / ${itemActionTarget.object_id}` : ''"
      impact-text="确认后该明细标记为已接收，接收人责任以原单实际归属与审计记录为准。"
      :submit="doAcceptItem"
      @success="loadAll"
    />

    <ReasonDialog
      v-model="reassignDialogVisible"
      title="异常明细重派（SM0908-1-A03）"
      action-label="确认重派"
      :target-summary="itemActionTarget ? `${itemActionTarget.resource} / ${itemActionTarget.object_id}` : ''"
      :submit="doReassignItem"
      @success="loadAll"
    >
      <el-form label-position="top">
        <el-form-item label="新接收人员工（必填）" required>
          <el-select v-model="reassignReceiver" filterable placeholder="选择在职/休假接收员工" data-test="reassign-receiver">
            <el-option
              v-for="e in employees.filter((x) => x.state === 'active' || x.state === 'leave')"
              :key="e.id"
              :label="`${e.name}（${e.staff_no}）`"
              :value="e.id"
            />
          </el-select>
        </el-form-item>
      </el-form>
    </ReasonDialog>
  </div>
</template>
