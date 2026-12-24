<script setup lang="ts">
import { computed, onMounted, reactive, ref, watch } from 'vue'
import { ElMessage } from 'element-plus'
import { getRecord, settingsApi } from '@/lib/api'
import type { SysDictItem } from '@/types/api'
import { paginate, uniqueStrings } from '@/lib/collection'
import { formatDateTime } from '@/lib/time'
import { useSessionStore } from '@/stores/session'
import { confirmDiscardIfDirty } from '@/lib/dialogs'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import ErrorBanner from '@/components/ErrorBanner.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import ReasonDialog from '@/components/ReasonDialog.vue'

const session = useSessionStore()

const items = ref<SysDictItem[]>([])
const loading = ref(false)
const error = ref<unknown>(null)

const groupFilter = ref('')
const groupKeyword = ref('')
const codeKeyword = ref('')
const activeFilter = ref('')
const page = ref(1)

const detailRow = ref<SysDictItem | null>(null)
const detailLoading = ref(false)
const detailError = ref<unknown>(null)

// 新建
const createVisible = ref(false)
const createForm = reactive({ group_code: '', code: '', label: '', parent_id: '', sort: 0 })
const createInitial = ref('')
const createError = ref<unknown>(null)
const createSaving = ref(false)

// 编辑
const editVisible = ref(false)
const editTarget = ref<SysDictItem | null>(null)
const editForm = reactive({ label: '', sort: 0 })
const editError = ref<unknown>(null)
const editSaving = ref(false)

// 启停
const transTarget = ref<SysDictItem | null>(null)
const transAction = ref<'sm1510-1-a01' | 'sm1510-1-a02'>('sm1510-1-a01')
const transVisible = ref(false)

const groups = computed(() => {
  const map = new Map<string, number>()
  for (const i of items.value) map.set(i.group_code, (map.get(i.group_code) || 0) + 1)
  return Array.from(map.entries())
    .map(([code, count]) => ({ code, count }))
    .sort((a, b) => a.code.localeCompare(b.code))
    .filter((g) => !groupKeyword.value.trim() || g.code.toLowerCase().includes(groupKeyword.value.trim().toLowerCase()))
})

const groupOptions = computed(() => uniqueStrings(items.value.map((i) => i.group_code)))
const itemMap = computed(() => new Map(items.value.map((i) => [i.id, i])))

const parentOptionsForCreate = computed(() =>
  items.value.filter((i) => i.group_code === createForm.group_code.trim()),
)

const filteredItems = computed(() => {
  const kw = codeKeyword.value.trim().toLowerCase()
  return items.value
    .filter((i) => {
      if (groupFilter.value && i.group_code !== groupFilter.value) return false
      if (activeFilter.value === 'true' && !i.active) return false
      if (activeFilter.value === 'false' && i.active) return false
      if (kw && !i.code.toLowerCase().includes(kw) && !i.label.toLowerCase().includes(kw)) return false
      return true
    })
    .sort((a, b) => a.sort - b.sort || a.code.localeCompare(b.code))
})
const pageResult = computed(() => paginate(filteredItems.value, page.value, 20))
watch([groupFilter, codeKeyword, activeFilter], () => (page.value = 1))
watch(
  () => pageResult.value.page,
  (p) => (page.value = p),
)

watch(
  () => createForm.group_code,
  () => {
    if (createForm.parent_id && !parentOptionsForCreate.value.some((p) => p.id === createForm.parent_id)) {
      createForm.parent_id = ''
    }
  },
)

async function loadAll() {
  loading.value = true
  error.value = null
  try {
    items.value = await settingsApi.dictItems()
    if (!groupFilter.value && groups.value.length) {
      groupFilter.value = groups.value[0]!.code
    }
  } catch (err) {
    error.value = err
    items.value = []
  } finally {
    loading.value = false
  }
}

onMounted(() => {
  void loadAll()
})

async function openDetail(row: SysDictItem) {
  detailRow.value = row
  detailLoading.value = true
  detailError.value = null
  try {
    detailRow.value = await getRecord<SysDictItem>('sys-dict-item', row.id)
  } catch (err) {
    // 详情读取失败时保留已授权列表行视图并提示
    detailError.value = err
  } finally {
    detailLoading.value = false
  }
}

function openCreate(prefillGroup?: string) {
  Object.assign(createForm, {
    group_code: prefillGroup ?? groupFilter.value ?? '',
    code: '',
    label: '',
    parent_id: '',
    sort: 0,
  })
  createInitial.value = JSON.stringify(createForm)
  createError.value = null
  createVisible.value = true
}

async function beforeCreateClose(done: () => void) {
  if (await confirmDiscardIfDirty(JSON.stringify(createForm) !== createInitial.value)) done()
}

async function submitCreate() {
  createError.value = null
  if (!createForm.group_code.trim() || !createForm.code.trim() || !createForm.label.trim()) {
    createError.value = new Error('字典分组、编码与显示名称均为必填项')
    return
  }
  createSaving.value = true
  try {
    await settingsApi.createDictItem({
      group_code: createForm.group_code.trim(),
      code: createForm.code.trim(),
      label: createForm.label.trim(),
      parent_id: createForm.parent_id || null,
      sort: createForm.sort,
    })
    groupFilter.value = createForm.group_code.trim()
    createVisible.value = false
    ElMessage.success('字典项已创建')
    await loadAll()
  } catch (err) {
    createError.value = err
  } finally {
    createSaving.value = false
  }
}

function openEdit(row: SysDictItem) {
  editTarget.value = row
  editForm.label = row.label
  editForm.sort = row.sort
  editError.value = null
  editVisible.value = true
}

async function submitEdit() {
  const target = editTarget.value
  if (!target) return
  editError.value = null
  const patch: { label?: string; sort?: number } = {}
  if (editForm.label.trim() && editForm.label.trim() !== target.label) patch.label = editForm.label.trim()
  if (editForm.sort !== target.sort) patch.sort = editForm.sort
  if (Object.keys(patch).length === 0) {
    editVisible.value = false
    ElMessage.warning('没有变更字段，未发起写入')
    return
  }
  editSaving.value = true
  try {
    const res = await settingsApi.updateDictItem(target.id, target.row_version, patch)
    target.row_version = res.row_version
    target.label = editForm.label.trim()
    target.sort = editForm.sort
    editVisible.value = false
    ElMessage.success('字典项已更新')
    await loadAll()
    if (detailRow.value?.id === target.id) await openDetail(target)
  } catch (err) {
    editError.value = err
  } finally {
    editSaving.value = false
  }
}

function openTrans(row: SysDictItem, action: 'sm1510-1-a01' | 'sm1510-1-a02') {
  transTarget.value = row
  transAction.value = action
  transVisible.value = true
}

async function doTrans(payload: { reason: string }) {
  if (!transTarget.value) return
  await settingsApi.transitionDictItem(transTarget.value.id, transTarget.value.row_version, transAction.value, payload.reason)
}
</script>

<template>
  <div class="page-wrap">
    <PageHeader
      title="字典管理"
      ui-code="UI-15-07"
      description="B1 范围：基础字典项分组、编码、层级、排序与启停（不含后续批次自定义字段）"
    >
      <template #breadcrumb>系统设置 / 字典管理（字典项）</template>
      <template #actions>
        <el-button :loading="loading" @click="loadAll">刷新</el-button>
        <el-button v-if="session.can('API-15-034')" type="primary" data-test="create-dict-btn" @click="openCreate()">新建字典项</el-button>
      </template>
    </PageHeader>

    <ErrorBanner :error="error" @close="error = null" @retry="loadAll" />

    <div class="dict-layout">
      <div class="panel">
        <div class="panel-title"><span>字典分组</span><span class="muted" style="font-size: 12px">{{ groups.length }}</span></div>
        <el-input v-model="groupKeyword" clearable placeholder="筛选分组编码" style="margin-bottom: 10px" />
        <div class="actions-row" style="margin-bottom: 8px">
          <el-button size="small" :type="groupFilter === '' ? 'primary' : 'default'" link @click="groupFilter = ''">全部分组（{{ items.length }}）</el-button>
        </div>
        <div v-if="groups.length" class="group-list">
          <button
            v-for="g in groups"
            :key="g.code"
            type="button"
            class="group-btn"
            :class="{ active: groupFilter === g.code }"
            @click="groupFilter = g.code"
          >
            <span class="mono">{{ g.code }}</span>
            <span class="muted" style="font-size: 12px">{{ g.count }} 项</span>
          </button>
        </div>
        <el-empty v-else description="暂无字典分组" :image-size="56" />
      </div>

      <div class="panel">
        <div class="query-bar">
          <el-input v-model="codeKeyword" clearable placeholder="搜索编码或显示名" />
          <el-select v-model="activeFilter" clearable class="small" placeholder="全部状态">
            <el-option label="启用" value="true" />
            <el-option label="停用" value="false" />
          </el-select>
        </div>

        <el-table v-if="pageResult.items.length || loading" :data="pageResult.items" v-loading="loading" row-key="id">
          <el-table-column prop="code" label="业务编码" min-width="120" />
          <el-table-column prop="label" label="显示名称" min-width="140" show-overflow-tooltip />
          <el-table-column label="上级项" min-width="120">
            <template #default="{ row }">{{ row.parent_id ? itemMap.get(row.parent_id)?.label || row.parent_id : '—（顶级）' }}</template>
          </el-table-column>
          <el-table-column prop="sort" label="排序" width="75" />
          <el-table-column label="状态" width="90">
            <template #default="{ row }"><StatusPill :value="row.active" :label="row.active ? '启用' : '停用'" /></template>
          </el-table-column>
          <el-table-column label="操作" width="230" fixed="right">
            <template #default="{ row }">
              <div class="actions-row">
                <el-button size="small" link type="primary" @click="openDetail(row)">详情</el-button>
                <el-button v-if="session.can('API-15-041')" size="small" link type="primary" @click="openEdit(row)">编辑</el-button>
                <el-button v-if="row.active && session.can('API-15-050')" size="small" link type="danger" @click="openTrans(row, 'sm1510-1-a01')">停用</el-button>
                <el-button v-if="!row.active && session.can('API-15-051')" size="small" link type="success" @click="openTrans(row, 'sm1510-1-a02')">启用</el-button>
              </div>
            </template>
          </el-table-column>
        </el-table>

        <EmptyBlock
          v-else
          :filter-empty="Boolean(codeKeyword || activeFilter)"
          description="当前分组下暂无字典项"
          :can-create="session.can('API-15-034') && !codeKeyword && !activeFilter"
          create-label="新建字典项"
          @clear="codeKeyword = ''; activeFilter = ''"
          @create="openCreate(groupFilter)"
        />

        <div class="pager-bar">
          <el-pagination v-model:current-page="page" :page-size="20" :total="pageResult.total" layout="total, prev, pager, next" />
        </div>
      </div>

      <div class="panel" v-loading="detailLoading">
        <div class="panel-title">规则与字典项详情</div>
        <el-alert type="info" :closable="false" style="margin-bottom: 12px" title="字典业务约束">
          <ul style="margin: 6px 0 0; padding-left: 18px; font-size: 12px; line-height: 20px">
            <li>同组（group_code）内业务编码 code 唯一（唯一约束 uq_sys_dict_item_code）。</li>
            <li>父子项须属于同一字典分组，禁止将节点挂到自身或下级形成循环。</li>
            <li>已被引用的字典项只停用、不删除；历史单据保留原显示快照。</li>
          </ul>
        </el-alert>
        <ErrorBanner :error="detailError" @close="detailError = null" />

        <template v-if="detailRow">
          <el-descriptions :column="1" border size="small">
            <el-descriptions-item label="分组">{{ detailRow.group_code }}</el-descriptions-item>
            <el-descriptions-item label="编码"><span class="mono">{{ detailRow.code }}</span></el-descriptions-item>
            <el-descriptions-item label="显示名称">{{ detailRow.label }}</el-descriptions-item>
            <el-descriptions-item label="上级">{{ detailRow.parent_id ? itemMap.get(detailRow.parent_id)?.label || detailRow.parent_id : '顶级项' }}</el-descriptions-item>
            <el-descriptions-item label="顺序">{{ detailRow.sort }}</el-descriptions-item>
            <el-descriptions-item label="状态"><StatusPill :value="detailRow.active" :label="detailRow.active ? '启用' : '停用'" /></el-descriptions-item>
            <el-descriptions-item label="版本">v{{ detailRow.row_version }}</el-descriptions-item>
            <el-descriptions-item label="更新时间">{{ formatDateTime(detailRow.updated_at) }}</el-descriptions-item>
          </el-descriptions>
        </template>
        <div v-else class="muted" style="font-size: 12px">点击列表「详情」加载单条记录详情（API-15-107）。</div>
        <div class="muted" style="font-size: 12px; margin-top: 12px">说明：自定义字段（sys-field，API-15-035/078 等）不在 B1 获批范围，后端未实现，本页不提供相关入口。</div>
      </div>
    </div>

    <el-drawer v-model="createVisible" title="新建字典项（API-15-034）" size="560px" :before-close="beforeCreateClose" destroy-on-close>
      <ErrorBanner :error="createError" @close="createError = null" />
      <el-form label-position="top">
        <el-form-item label="所属字典分组 group_code（可输入新分组）" required>
          <el-select v-model="createForm.group_code" filterable allow-create default-first-option placeholder="选择已有分组或输入新分组编码" style="width: 100%">
            <el-option v-for="g in groupOptions" :key="g" :label="g" :value="g" />
          </el-select>
        </el-form-item>
        <el-form-item label="业务编码 code（同组唯一）" required>
          <el-input v-model="createForm.code" maxlength="64" />
        </el-form-item>
        <el-form-item label="显示名称 label" required>
          <el-input v-model="createForm.label" maxlength="120" />
        </el-form-item>
        <el-form-item label="上级项 parent_id（仅限同分组选项）">
          <el-select v-model="createForm.parent_id" clearable filterable placeholder="不选则为顶级项" style="width: 100%">
            <el-option v-for="i in parentOptionsForCreate" :key="i.id" :label="`${i.label}（${i.code}）`" :value="i.id" />
          </el-select>
        </el-form-item>
        <el-form-item label="排序值 sort">
          <el-input-number v-model="createForm.sort" :min="-99999" :max="999999" />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button :disabled="createSaving" @click="beforeCreateClose(() => (createVisible = false))">取消</el-button>
        <el-button type="primary" :loading="createSaving" @click="submitCreate">创建字典项</el-button>
      </template>
    </el-drawer>

    <el-dialog v-model="editVisible" title="修改字典项（API-15-041）" width="480px" :close-on-click-modal="false">
      <ErrorBanner :error="editError" @close="editError = null" />
      <el-form label-position="top">
        <el-form-item label="显示名称 label">
          <el-input v-model="editForm.label" maxlength="120" />
        </el-form-item>
        <el-form-item label="排序值 sort">
          <el-input-number v-model="editForm.sort" />
        </el-form-item>
      </el-form>
      <div class="muted" style="font-size: 12px">只提交发生变化的字段并携带当前版本 If-Match: "{{ editTarget?.row_version }}"。</div>
      <template #footer>
        <el-button :disabled="editSaving" @click="editVisible = false">取消</el-button>
        <el-button type="primary" :loading="editSaving" @click="submitEdit">保存</el-button>
      </template>
    </el-dialog>

    <ReasonDialog
      v-model="transVisible"
      :title="transAction === 'sm1510-1-a01' ? '停用字典项' : '启用字典项'"
      :action-label="transAction === 'sm1510-1-a01' ? '确认停用' : '确认启用'"
      :target-summary="transTarget ? `${transTarget.group_code} / ${transTarget.code}（${transTarget.label}）` : ''"
      :impact-text="transAction === 'sm1510-1-a01' ? '停用后停止新业务选择该项；已引用它的历史单据仍保留原值快照。' : '启用前请确认同组编码未冲突，启用后恢复新业务可选范围。'"
      :danger="transAction === 'sm1510-1-a01'"
      :reason-max="500"
      :submit="doTrans"
      @success="loadAll"
    />
  </div>
</template>

<style scoped>
.dict-layout {
  display: grid;
  grid-template-columns: 240px minmax(0, 1fr) 310px;
  gap: 16px;
  align-items: start;
}

.group-list {
  display: flex;
  flex-direction: column;
  gap: 4px;
  max-height: 520px;
  overflow: auto;
}

.group-btn {
  display: flex;
  justify-content: space-between;
  align-items: center;
  padding: 10px 12px;
  border: 1px solid transparent;
  border-radius: 6px;
  background: transparent;
  cursor: pointer;
  color: var(--color-text);
  text-align: left;
}

.group-btn:hover {
  background: #F3F6FB;
}

.group-btn.active {
  background: #EAF1FF;
  border-color: var(--color-primary);
  color: var(--color-primary);
}

@media (max-width: 1279px) {
  .dict-layout {
    grid-template-columns: 220px minmax(0, 1fr);
  }
  .dict-layout > :last-child {
    grid-column: 2;
  }
}

@media (max-width: 991px) {
  .dict-layout {
    grid-template-columns: minmax(0, 1fr);
  }
  .dict-layout > :last-child {
    grid-column: auto;
  }
}
</style>
