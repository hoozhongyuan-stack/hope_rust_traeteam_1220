<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { ElMessage } from 'element-plus'
import { orgApi, settingsApi } from '@/lib/api'
import type { OrgDept, OrgEmployee, OrgHead, SysEntity } from '@/types/api'
import { buildTree, descendantIds } from '@/lib/collection'
import { formatDateTime, localInputToRfc3339 } from '@/lib/time'
import { transitionsFor, type TransitionSpec } from '@/lib/stateMachine'
import { confirmDiscardIfDirty } from '@/lib/dialogs'
import { useSessionStore } from '@/stores/session'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import ErrorBanner from '@/components/ErrorBanner.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import ReasonDialog from '@/components/ReasonDialog.vue'

const session = useSessionStore()

const depts = ref<OrgDept[]>([])
const heads = ref<OrgHead[]>([])
const employees = ref<OrgEmployee[]>([])
const entities = ref<SysEntity[]>([])
const loading = ref(false)
const error = ref<unknown>(null)
const selectedId = ref<string>('')

const keyword = ref('')
const entityFilter = ref('')

// 新建/编辑抽屉
const editDrawer = ref(false)
const drawerMode = ref<'create' | 'edit'>('create')
const formInitial = ref('')
const deptForm = reactive({ code: '', name: '', parent_id: '', entity_id: '', sort: 0 })
const drawerSubmitting = ref(false)
const drawerError = ref<unknown>(null)

// 层级调整
const reparentVisible = ref(false)
const reparentParentId = ref('')
const reparentError = ref<unknown>(null)
const reparentSubmitting = ref(false)

// 负责人
const headDrawer = ref(false)
const headForm = reactive({ employee_id: '', kind: 'head' as 'head' | 'acting', starts_at: '', ends_at: '', reason: '' })
const headError = ref<unknown>(null)
const headSubmitting = ref(false)

// 状态流转
const transitionTarget = ref<OrgDept | null>(null)
const transitionSpec = ref<TransitionSpec | null>(null)
const transitionVisible = ref(false)

const entityMap = computed(() => new Map(entities.value.map((e) => [e.id, e.name])))
const employeeMap = computed(() => new Map(employees.value.map((e) => [e.id, `${e.name}（${e.staff_no}）`])))
const deptMap = computed(() => new Map(depts.value.map((d) => [d.id, d])))

const selectedDept = computed(() => depts.value.find((d) => d.id === selectedId.value) || null)

const treeData = computed(() => {
  const kw = keyword.value.trim().toLowerCase()
  let list = depts.value
  if (entityFilter.value) {
    list = list.filter((d) => d.entity_id === entityFilter.value)
  }
  if (kw) {
    const keep = new Set<string>()
    for (const d of list) {
      if (d.name.toLowerCase().includes(kw) || d.code.toLowerCase().includes(kw)) {
        let cur: OrgDept | undefined = d
        const seen = new Set<string>()
        while (cur && !seen.has(cur.id)) {
          seen.add(cur.id)
          keep.add(cur.id)
          cur = cur.parent_id ? deptMap.value.get(cur.parent_id) : undefined
        }
      }
    }
    list = list.filter((d) => keep.has(d.id))
  }
  return buildTree(list).map(function convert(n): { id: string; name: string; label: string; children: unknown[] } {
    return {
      id: n.data.id,
      name: n.data.name,
      label: `${n.data.name}（${n.data.code}）`,
      children: n.children.map(convert),
    }
  })
})

const filterActive = computed(() => Boolean(keyword.value.trim() || entityFilter.value))

const childDepts = computed(() =>
  selectedDept.value
    ? depts.value.filter((d) => d.parent_id === selectedDept.value!.id).sort((a, b) => a.sort - b.sort)
    : [],
)

const selectedHeads = computed(() =>
  heads.value
    .filter((h) => h.dept_id === selectedId.value)
    .sort((a, b) => (b.starts_at || '').localeCompare(a.starts_at || '')),
)

const excludedParentIds = computed(() =>
  selectedDept.value ? descendantIds(depts.value, selectedDept.value.id) : new Set<string>(),
)

const parentOptions = computed(() =>
  depts.value.filter((d) => d.state === 'active' && (!selectedDept.value || !excludedParentIds.value.has(d.id))),
)

const newParentPath = computed(() => {
  const names: string[] = []
  let cur = reparentParentId.value ? deptMap.value.get(reparentParentId.value) : undefined
  const seen = new Set<string>()
  while (cur && !seen.has(cur.id)) {
    seen.add(cur.id)
    names.unshift(cur.name)
    cur = cur.parent_id ? deptMap.value.get(cur.parent_id) : undefined
  }
  if (selectedDept.value) names.push(selectedDept.value.name)
  return names.join(' / ')
})

const availableTransitions = computed(() => {
  if (!selectedDept.value) return []
  return transitionsFor('org_dept', selectedDept.value as unknown as Record<string, unknown>).filter((t) =>
    session.can(t.apiId),
  )
})

async function loadAll() {
  loading.value = true
  error.value = null
  try {
    depts.value = await orgApi.depts()
    if (selectedId.value && !depts.value.some((d) => d.id === selectedId.value)) selectedId.value = ''
    if (!selectedId.value && depts.value.length) selectedId.value = buildTree(depts.value)[0]?.data.id || depts.value[0]!.id
  } catch (err) {
    error.value = err
    depts.value = []
  } finally {
    loading.value = false
  }
  const [hRes, empRes, entRes] = await Promise.allSettled([
    orgApi.heads(),
    orgApi.employees(),
    settingsApi.entities(),
  ])
  heads.value = hRes.status === 'fulfilled' ? hRes.value : []
  employees.value = empRes.status === 'fulfilled' ? empRes.value : []
  entities.value = entRes.status === 'fulfilled' ? entRes.value : []
}

onMounted(() => {
  void loadAll()
})

function onTreeNodeClick(data: { id: string }) {
  selectedId.value = data.id
}

function openCreate() {
  drawerMode.value = 'create'
  Object.assign(deptForm, {
    code: '',
    name: '',
    parent_id: selectedDept.value?.state === 'active' ? selectedDept.value.id : '',
    entity_id: selectedDept.value?.entity_id || '',
    sort: 0,
  })
  formInitial.value = JSON.stringify(deptForm)
  drawerError.value = null
  editDrawer.value = true
}

function openEdit() {
  if (!selectedDept.value) return
  drawerMode.value = 'edit'
  Object.assign(deptForm, {
    code: selectedDept.value.code,
    name: selectedDept.value.name,
    parent_id: selectedDept.value.parent_id || '',
    entity_id: selectedDept.value.entity_id || '',
    sort: selectedDept.value.sort,
  })
  formInitial.value = JSON.stringify({ name: deptForm.name, sort: deptForm.sort })
  drawerError.value = null
  editDrawer.value = true
}

async function beforeDrawerClose(done: () => void) {
  const current =
    drawerMode.value === 'edit'
      ? JSON.stringify({ name: deptForm.name, sort: deptForm.sort })
      : JSON.stringify(deptForm)
  const dirty = current !== formInitial.value
  if (await confirmDiscardIfDirty(dirty)) done()
}

async function submitDept() {
  drawerError.value = null
  if (!deptForm.name.trim()) {
    drawerError.value = new Error('部门名称不能为空')
    return
  }
  if (drawerMode.value === 'create' && !deptForm.code.trim()) {
    drawerError.value = new Error('部门编码不能为空')
    return
  }
  drawerSubmitting.value = true
  try {
    if (drawerMode.value === 'create') {
      await orgApi.createDept({
        code: deptForm.code.trim(),
        name: deptForm.name.trim(),
        parent_id: deptForm.parent_id || null,
        entity_id: deptForm.entity_id || null,
      })
      ElMessage.success('部门已创建')
    } else if (selectedDept.value) {
      const patch: { name?: string; sort?: number } = {}
      if (deptForm.name.trim() !== selectedDept.value.name) patch.name = deptForm.name.trim()
      if (deptForm.sort !== selectedDept.value.sort) patch.sort = deptForm.sort
      if (Object.keys(patch).length === 0) {
        ElMessage.warning('没有变更字段，未发起写入')
        editDrawer.value = false
        return
      }
      await orgApi.updateDept(selectedDept.value.id, selectedDept.value.row_version, patch)
      ElMessage.success('部门资料已保存')
    }
    editDrawer.value = false
    await loadAll()
  } catch (err) {
    drawerError.value = err
  } finally {
    drawerSubmitting.value = false
  }
}

function openReparent() {
  reparentParentId.value = selectedDept.value?.parent_id || ''
  reparentError.value = null
  reparentVisible.value = true
}

async function submitReparent() {
  if (!selectedDept.value) return
  reparentError.value = null
  reparentSubmitting.value = true
  try {
    await orgApi.reparentDept(
      selectedDept.value.id,
      selectedDept.value.row_version,
      reparentParentId.value || null,
    )
    reparentVisible.value = false
    ElMessage.success('部门层级已调整')
    await loadAll()
  } catch (err) {
    reparentError.value = err
  } finally {
    reparentSubmitting.value = false
  }
}

function openTransition(t: TransitionSpec) {
  transitionTarget.value = selectedDept.value
  transitionSpec.value = t
  transitionVisible.value = true
}

async function doTransition(payload: { reason: string }) {
  const target = transitionTarget.value
  const spec = transitionSpec.value
  if (!target || !spec) return
  await orgApi.transition('org-dept', target.id, spec.code, target.row_version, { reason: payload.reason })
}

function openHeadForm() {
  Object.assign(headForm, {
    employee_id: '',
    kind: 'head',
    starts_at: '',
    ends_at: '',
    reason: '',
  })
  // 输入使用本地 datetime-local 格式
  const now = new Date()
  headForm.starts_at = `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, '0')}-${String(now.getDate()).padStart(2, '0')}T${String(now.getHours()).padStart(2, '0')}:${String(now.getMinutes()).padStart(2, '0')}`
  headError.value = null
  headDrawer.value = true
}

const headFormInvalidReason = computed(() => {
  if (!headForm.employee_id) return '请选择负责员工'
  if (headForm.kind === 'acting' && !headForm.ends_at) return '代管（acting）必须填写截止时间'
  if (headForm.ends_at && headForm.ends_at <= headForm.starts_at) return '截止时间必须晚于开始时间'
  return ''
})

async function submitHead() {
  if (!selectedDept.value || headFormInvalidReason.value) return
  headError.value = null
  headSubmitting.value = true
  try {
    await orgApi.setHead(selectedDept.value.id, selectedDept.value.row_version, {
      employee_id: headForm.employee_id,
      kind: headForm.kind,
      starts_at: localInputToRfc3339(headForm.starts_at),
      ends_at: headForm.ends_at ? localInputToRfc3339(headForm.ends_at) : null,
      reason: headForm.reason.trim() || null,
    })
    headDrawer.value = false
    ElMessage.success('负责人任期已登记')
    const [h] = await Promise.allSettled([orgApi.heads()])
    if (h.status === 'fulfilled') heads.value = h.value
  } catch (err) {
    headError.value = err
  } finally {
    headSubmitting.value = false
  }
}
</script>

<template>
  <div class="page-wrap">
    <PageHeader
      title="组织树与部门负责人"
      ui-code="UI-09-01"
      description="部门树、资料维护、层级防环与负责人任期管理"
    >
      <template #breadcrumb>组织架构与权限 / 组织树与部门负责人</template>
      <template #actions>
        <el-button :loading="loading" @click="loadAll">刷新</el-button>
        <el-button v-if="session.can('API-09-001')" type="primary" data-test="open-create-dept" @click="openCreate">
          新建部门
        </el-button>
      </template>
    </PageHeader>

    <ErrorBanner :error="error" @close="error = null" @retry="loadAll" />

    <div class="dept-layout">
      <div class="panel" v-loading="loading">
        <div class="panel-title"><span>组织树</span><span class="muted" style="font-size: 12px">{{ depts.length }} 个部门</span></div>
        <el-input v-model="keyword" clearable placeholder="搜索部门名称或编码" style="margin-bottom: 10px" />
        <el-select v-model="entityFilter" clearable placeholder="全部签约主体" style="width: 100%; margin-bottom: 12px">
          <el-option v-for="e in entities" :key="e.id" :label="e.name" :value="e.id" />
        </el-select>
        <el-tree
          v-if="treeData.length"
          :data="treeData"
          node-key="id"
          default-expand-all
          highlight-current
          :current-node-key="selectedId"
          :props="{ label: 'label', children: 'children' }"
          @node-click="onTreeNodeClick"
        />
        <EmptyBlock
          v-else-if="!loading && !error"
          :filter-empty="filterActive"
          description="暂无可见部门"
          :can-create="session.can('API-09-001') && !filterActive"
          create-label="新建部门"
          @clear="keyword = ''; entityFilter = ''"
          @create="openCreate"
        />
      </div>

      <div class="page-wrap">
        <div class="panel">
          <template v-if="selectedDept">
            <div class="panel-title">
              <span>{{ selectedDept.name }}（{{ selectedDept.code }}）</span>
              <StatusPill :value="selectedDept.state" context="org_dept" />
            </div>
            <el-descriptions :column="2" border>
              <el-descriptions-item label="上级部门">
                {{ selectedDept.parent_id ? deptMap.get(selectedDept.parent_id)?.name || selectedDept.parent_id : '根部门（无上级）' }}
              </el-descriptions-item>
              <el-descriptions-item label="所属主体">
                {{ selectedDept.entity_id ? entityMap.get(selectedDept.entity_id) || selectedDept.entity_id : '未指定主体' }}
              </el-descriptions-item>
              <el-descriptions-item label="同级顺序">{{ selectedDept.sort }}</el-descriptions-item>
              <el-descriptions-item label="数据版本">
                <span class="mono">v{{ selectedDept.row_version }}</span>
              </el-descriptions-item>
              <el-descriptions-item label="最近更新" :span="2">{{ formatDateTime(selectedDept.updated_at) }}（北京时间）</el-descriptions-item>
            </el-descriptions>

            <div class="actions-row" style="margin-top: 16px">
              <el-button v-if="session.can('API-09-035')" type="primary" plain data-test="edit-dept" @click="openEdit">修改基础资料</el-button>
              <el-button v-if="session.can('API-09-002')" plain @click="openReparent">调整部门层级</el-button>
              <el-button
                v-for="t in availableTransitions"
                :key="t.code"
                :type="t.danger ? 'danger' : 'success'"
                plain
                @click="openTransition(t)"
              >
                {{ t.label }}
              </el-button>
            </div>
            <div class="muted" style="font-size: 12px; margin-top: 8px">
              部门停用前置：下级部门、在任任职和业务归属须先完成迁移，否则服务端按前置条件拒绝（09_038_GUARD）。所有修改携带当前版本 If-Match: "{{ selectedDept.row_version }}"。
            </div>

            <el-divider />
            <div class="panel-title">下级部门（{{ childDepts.length }}）</div>
            <el-table v-if="childDepts.length" :data="childDepts" size="small">
              <el-table-column prop="code" label="编码" width="120" />
              <el-table-column prop="name" label="名称" min-width="140" />
              <el-table-column label="状态" width="100">
                <template #default="{ row }"><StatusPill :value="row.state" context="org_dept" /></template>
              </el-table-column>
            </el-table>
            <div v-else class="muted" style="font-size: 12px">暂无下级部门</div>
          </template>
          <el-empty v-else description="请选择左侧部门查看详情与负责人任期" />
        </div>
      </div>

      <div class="panel">
        <div class="panel-title">
          <span>负责人任期轴</span>
          <el-button v-if="session.can('API-09-003') && selectedDept?.state === 'active'" size="small" type="primary" plain @click="openHeadForm">
            指定负责人
          </el-button>
        </div>
        <el-timeline v-if="selectedHeads.length" style="padding-left: 4px">
          <el-timeline-item
            v-for="h in selectedHeads"
            :key="h.id"
            :timestamp="`${formatDateTime(h.starts_at)} 起`"
            placement="top"
            :type="h.kind === 'head' ? 'primary' : 'warning'"
          >
            <div style="font-weight: 600">{{ employeeMap.get(h.employee_id) || h.employee_id }}</div>
            <div style="font-size: 12px" class="muted">
              {{ h.kind === 'head' ? '主责负责人（同一时点唯一）' : '临时代管（须有截止日期）' }} · 截止：{{ h.ends_at ? formatDateTime(h.ends_at) : '未设截止' }}
            </div>
            <div v-if="h.reason" style="font-size: 12px; margin-top: 4px">依据：{{ h.reason }}</div>
          </el-timeline-item>
        </el-timeline>
        <el-empty v-else description="该部门暂无负责人任期记录" :image-size="64" />
      </div>
    </div>

    <!-- 新建/编辑部门抽屉 -->
    <el-drawer v-model="editDrawer" :title="drawerMode === 'create' ? '新建部门（API-09-001）' : '修改部门基础资料（API-09-035）'" size="560px" :before-close="beforeDrawerClose" destroy-on-close>
      <ErrorBanner :error="drawerError" @close="drawerError = null" />
      <el-form label-position="top">
        <el-form-item v-if="drawerMode === 'create'" label="部门编码（必填）" required>
          <el-input v-model="deptForm.code" maxlength="40" placeholder="唯一编码，如 RD-01" />
        </el-form-item>
        <el-form-item label="部门名称（必填）" required>
          <el-input v-model="deptForm.name" maxlength="120" />
        </el-form-item>
        <el-form-item label="同级顺序">
          <el-input-number v-model="deptForm.sort" :min="0" :max="999999" />
        </el-form-item>
        <el-form-item v-if="drawerMode === 'create'" label="上级部门">
          <el-select v-model="deptForm.parent_id" clearable filterable placeholder="不选则为根部门">
            <el-option v-for="d in depts.filter((x) => x.state === 'active')" :key="d.id" :label="`${d.name}（${d.code}）`" :value="d.id" />
          </el-select>
        </el-form-item>
        <el-form-item v-if="drawerMode === 'create'" label="默认签约主体">
          <el-select v-model="deptForm.entity_id" clearable filterable placeholder="选择签约主体（可选）">
            <el-option v-for="e in entities.filter((x) => x.active)" :key="e.id" :label="e.name" :value="e.id" />
          </el-select>
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button :disabled="drawerSubmitting" @click="beforeDrawerClose(() => (editDrawer = false))">取消</el-button>
        <el-button type="primary" :loading="drawerSubmitting" data-test="submit-dept" @click="submitDept">保存</el-button>
      </template>
    </el-drawer>

    <!-- 层级调整弹窗 -->
    <el-dialog v-model="reparentVisible" title="调整部门层级" width="560px" :close-on-click-modal="false">
      <ErrorBanner :error="reparentError" @close="reparentError = null" />
      <p class="muted">禁止将部门移动到自身或其下级节点下；调整后服务端重算管辖范围与数据可见范围。</p>
      <el-form label-position="top">
        <el-form-item label="新上级部门（清空则设为根部门）">
          <el-select v-model="reparentParentId" clearable filterable style="width: 100%">
            <el-option v-for="d in parentOptions" :key="d.id" :label="`${d.name}（${d.code}）`" :value="d.id" />
          </el-select>
        </el-form-item>
      </el-form>
      <div class="panel" style="padding: 12px; background: #F3F6FB">
        <div class="muted" style="font-size: 12px">调整后路径预览</div>
        <div style="font-weight: 600">{{ newParentPath || '—' }}</div>
      </div>
      <template #footer>
        <el-button :disabled="reparentSubmitting" @click="reparentVisible = false">取消</el-button>
        <el-button type="primary" :loading="reparentSubmitting" @click="submitReparent">确认调整层级</el-button>
      </template>
    </el-dialog>

    <!-- 负责人表单 -->
    <el-dialog v-model="headDrawer" :title="`指定部门负责人 · ${selectedDept?.name || ''}`" width="560px" :close-on-click-modal="false">
      <ErrorBanner :error="headError" @close="headError = null" />
      <el-form label-position="top">
        <el-form-item label="负责员工（在职或休假员工）" required>
          <el-select v-model="headForm.employee_id" filterable placeholder="选择员工" style="width: 100%">
            <el-option
              v-for="e in employees.filter((x) => x.state === 'active' || x.state === 'leave')"
              :key="e.id"
              :label="`${e.name}（${e.staff_no}）`"
              :value="e.id"
            />
          </el-select>
        </el-form-item>
        <el-form-item label="任期类型" required>
          <el-radio-group v-model="headForm.kind">
            <el-radio value="head">主责负责人（head）</el-radio>
            <el-radio value="acting">临时代管（acting）</el-radio>
          </el-radio-group>
        </el-form-item>
        <div style="display: grid; grid-template-columns: 1fr 1fr; gap: 12px">
          <el-form-item label="起始时间（RFC3339）" required>
            <el-input v-model="headForm.starts_at" type="datetime-local" />
          </el-form-item>
          <el-form-item :label="headForm.kind === 'acting' ? '截止时间（代管必填）' : '截止时间（可选）'" :required="headForm.kind === 'acting'">
            <el-input v-model="headForm.ends_at" type="datetime-local" />
          </el-form-item>
        </div>
        <el-form-item label="任命依据">
          <el-input v-model="headForm.reason" type="textarea" :rows="2" maxlength="500" />
        </el-form-item>
      </el-form>
      <div v-if="headFormInvalidReason" class="text-danger" style="font-size: 12px; margin-bottom: 8px">{{ headFormInvalidReason }}</div>
      <template #footer>
        <el-button :disabled="headSubmitting" @click="headDrawer = false">取消</el-button>
        <el-button type="primary" :loading="headSubmitting" :disabled="Boolean(headFormInvalidReason)" @click="submitHead">保存负责人任期</el-button>
      </template>
    </el-dialog>

    <ReasonDialog
      v-model="transitionVisible"
      :title="transitionSpec?.label || '部门状态流转'"
      :action-label="transitionSpec?.label || '确认提交'"
      :target-summary="transitionTarget ? `${transitionTarget.name}（${transitionTarget.code}）· 当前版本 v${transitionTarget.row_version}` : ''"
      :impact-text="transitionSpec?.danger ? '停用部门将阻断新业务分配；若仍有未迁移子部门或在岗人员，服务端将拒绝。停用会写不可篡改审计。' : '恢复前服务端将校验上级部门可用且无循环层级。'"
      :danger="Boolean(transitionSpec?.danger)"
      :reason-max="500"
      :submit="doTransition"
      @success="loadAll"
    />
  </div>
</template>

<style scoped>
.dept-layout {
  display: grid;
  grid-template-columns: 280px minmax(0, 1fr) 340px;
  gap: 16px;
  align-items: start;
}

@media (max-width: 1439px) {
  .dept-layout {
    grid-template-columns: 250px minmax(0, 1fr);
  }
  .dept-layout > :last-child {
    grid-column: 2;
  }
}

@media (max-width: 991px) {
  .dept-layout {
    grid-template-columns: minmax(0, 1fr);
  }
  .dept-layout > :last-child {
    grid-column: auto;
  }
}
</style>
