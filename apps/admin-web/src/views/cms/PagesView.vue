<script setup lang="ts">
import { computed, onMounted, reactive, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { ElMessage } from 'element-plus'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import ErrorBanner from '@/components/ErrorBanner.vue'
import ActionButton from '@/components/b2/ActionButton.vue'
import ContractGapAlert from '@/components/b2/ContractGapAlert.vue'
import SiteSelect from '@/components/b2/SiteSelect.vue'
import TransitionActionGroup from '@/components/b2/TransitionActionGroup.vue'
import VersionConflictCard from '@/components/b2/VersionConflictCard.vue'
import { listRecords, cmsB2Api } from '@/lib/apiB2'
import { provideB2Context } from '@/composables/b2Context'
import { buildTree, paginate } from '@/lib/collection'
import { PAGE_KIND_OPTIONS } from '@/lib/b2Catalog'
import { enumLabel, str, type Row } from '@/lib/b2Types'
import type { TransitionOption } from '@/lib/b2Logic'
import { buildPatchBody } from '@/lib/b2Logic'
import { formatDateTime } from '@/lib/time'

const route = useRoute()
const router = useRouter()
const ctx = provideB2Context()

const sites = ref<Row[]>([])
const directories = ref<Row[]>([])
const pages = ref<Row[]>([])
const pageVersions = ref<Row[]>([])
const loading = ref(true)
const error = ref<unknown>(null)
const siteId = ref(typeof route.query.site === 'string' ? route.query.site : '')
const terminal = ref<'all' | 'pc' | 'h5'>('all')
const positionFilter = ref('')
const selectedDirId = ref('')
const keyword = ref('')
const statusFilter = ref('')
const page = ref(1)
const pageSize = ref(20)
const compact = ref(false)

const createOpen = ref(false)
const createForm = reactive({ title: '', kind: 'page', path: '', group_name: '' })
const createError = ref('')
const saving = ref(false)

const editOpen = ref(false)
const editTarget = ref<Row | null>(null)
const editForm = reactive({ title: '', path: '', group_name: '' })
const editError = ref('')

const versionDrawer = ref(false)
const versionPage = ref<Row | null>(null)
const transTarget = ref<{ row: Row; opt: TransitionOption } | null>(null)
const transReason = ref('')
const transOpen = ref(false)

interface DirTreeInput {
  id: string
  parent_id: string | null
  sort: number
  name: string
  terminal: string
  position: string
  enabled: unknown
}

const dirTrees = computed(() => {
  const scoped = directories.value.filter((d) => !siteId.value || str(d, 'site_id') === siteId.value)
  const byTerminal = scoped.filter((d) => {
    if (terminal.value !== 'all' && str(d, 'terminal') !== terminal.value) return false
    if (positionFilter.value && str(d, 'position') !== positionFilter.value) return false
    return true
  })
  const mapped: DirTreeInput[] = byTerminal.map((d) => ({
    id: str(d, 'id'),
    parent_id: str(d, 'parent_id') || null,
    sort: Number(d.sort || 0),
    name: str(d, 'title'),
    terminal: str(d, 'terminal'),
    position: str(d, 'position'),
    enabled: d.enabled,
  }))
  return buildTree(mapped)
})

const dirPageIds = computed(() => {
  if (!selectedDirId.value) return null
  const ids = new Set<string>()
  const stack = [selectedDirId.value]
  while (stack.length) {
    const cur = stack.pop()!
    ids.add(cur)
    directories.value.forEach((d) => {
      if (str(d, 'parent_id') === cur) stack.push(str(d, 'id'))
    })
  }
  const pageIds = new Set<string>()
  directories.value.forEach((d) => {
    if (ids.has(str(d, 'id')) && str(d, 'page_id')) pageIds.add(str(d, 'page_id'))
  })
  return pageIds
})

const sitePages = computed(() => pages.value.filter((p) => !siteId.value || str(p, 'site_id') === siteId.value))

const filteredPages = computed(() => {
  const kw = keyword.value.trim().toLowerCase()
  return sitePages.value.filter((p) => {
    if (dirPageIds.value && !dirPageIds.value.has(str(p, 'id'))) return false
    if (statusFilter.value && str(p, 'status') !== statusFilter.value) return false
    if (kw && !`${str(p, 'title')} ${str(p, 'path')} ${str(p, 'group_name')}`.toLowerCase().includes(kw)) return false
    return true
  })
})

const paged = computed(() => paginate(filteredPages.value, page.value, pageSize.value))

const currentPageVersions = computed(() => {
  if (!versionPage.value) return []
  const pid = str(versionPage.value, 'id')
  return pageVersions.value
    .filter((v) => str(v, 'page_id') === pid)
    .sort((a, b) => Number(b.revision || 0) - Number(a.revision || 0))
})

watch(siteId, (v) => {
  selectedDirId.value = ''
  page.value = 1
  router.replace({ query: { ...route.query, site: v || undefined } })
})

async function loadAll() {
  loading.value = true
  error.value = null
  try {
    const tasks: Promise<unknown>[] = []
    tasks.push(ctx.guardedLoad('cms-page', () => listRecords('cms-page'), (r) => (pages.value = r), (e) => (error.value = e)))
    tasks.push(ctx.guardedLoad('cms-directory', () => listRecords('cms-directory'), (r) => (directories.value = r)))
    tasks.push(ctx.guardedLoad('cms-page-version', () => listRecords('cms-page-version'), (r) => (pageVersions.value = r)))
    tasks.push(ctx.guardedLoad('cms-site', () => listRecords('cms-site'), (r) => (sites.value = r)))
    await Promise.all(tasks)
    if (!siteId.value && sites.value.length) siteId.value = str(sites.value[0], 'id')
  } finally {
    loading.value = false
  }
}

onMounted(() => {
  void loadAll().then(() => {
    const focus = typeof route.query.focus === 'string' ? route.query.focus : ''
    if (focus) {
      const found = pages.value.find((p) => str(p, 'id') === focus)
      if (found) openEdit(found)
    }
  })
})

function openCreate() {
  Object.assign(createForm, { title: '', kind: 'page', path: `/${Date.now().toString(36).slice(-5)}`, group_name: '' })
  createError.value = ''
  createOpen.value = true
}

async function submitCreate() {
  createError.value = ''
  const sid = siteId.value
  const path = createForm.path.trim()
  if (!sid) {
    createError.value = '请先选择目标站点'
    return
  }
  if (!createForm.title.trim()) {
    createError.value = '页面标题不能为空'
    return
  }
  if (!path.startsWith('/') || path.startsWith('//')) {
    createError.value = '页面路径必须以单个 / 开头（同站 path 唯一）'
    return
  }
  await ctx.runAction(
    'page.create',
    () =>
      cmsB2Api.createPage({
        site_id: sid,
        title: createForm.title.trim(),
        kind: createForm.kind,
        path,
        ...(createForm.group_name.trim() ? { group_name: createForm.group_name.trim() } : {}),
      }),
    {
      successText: '页面草稿已建档（draft）；请前往装修保存草稿并提审，在发布批次中上线',
      onSuccess: async () => {
        createOpen.value = false
        await loadAll()
      },
    },
  )
}

function openEdit(row: Row) {
  editTarget.value = row
  Object.assign(editForm, { title: str(row, 'title'), path: str(row, 'path'), group_name: str(row, 'group_name') })
  editError.value = ''
  editOpen.value = true
}

async function submitEdit() {
  if (!editTarget.value) return
  editError.value = ''
  const patch = buildPatchBody(editForm, editTarget.value, ['title', 'path', 'group_name'])
  if (!patch.ok) {
    editError.value = patch.error || '无变更'
    return
  }
  if (patch.body.path !== undefined && !String(patch.body.path).startsWith('/')) {
    editError.value = '路径必须以 / 开头'
    return
  }
  const row = editTarget.value
  saving.value = true
  try {
    const res = await ctx.runAction(
      'page.update',
      () => cmsB2Api.updatePage(str(row, 'id'), patch.body, Number(row.row_version || 1)),
      {
        successText: '页面基础资料已更新',
        onSuccess: async () => {
          editOpen.value = false
          await loadAll()
        },
        localBody: patch.body,
        latestLoader: () => listRecords('cms-page').then((rows) => rows.find((x) => str(x, 'id') === str(row, 'id')) || {}),
        retryTask: (nv) => cmsB2Api.updatePage(str(row, 'id'), patch.body, nv),
        fieldLabels: { title: '页面标题', path: '访问路径', group_name: '栏目分组' },
      },
    )
    void res
  } finally {
    saving.value = false
  }
}

async function openVersions(row: Row) {
  versionPage.value = row
  versionDrawer.value = true
  await ctx.guardedLoad('cms-page-version', () => listRecords('cms-page-version'), (r) => (pageVersions.value = r))
}

function startTransition(row: Row, opt: TransitionOption) {
  transTarget.value = { row, opt }
  transReason.value = opt.reasonDefault
  transOpen.value = true
}

async function submitTransition() {
  if (!transTarget.value) return
  if (!transReason.value.trim()) {
    ElMessage.warning('请填写操作原因（1~500 字）')
    return
  }
  const { row, opt } = transTarget.value
  await ctx.runAction(
    opt.ruleId,
    () => cmsB2Api.cmsAction('cms-page-version', str(row, 'id'), opt.act, { reason: transReason.value.trim() }, Number(row.row_version || 1)),
    {
      successText: `${opt.label}成功`,
      throwOnError: false,
      onSuccess: async () => {
        transOpen.value = false
        await loadAll()
      },
    },
  )
}

function goDecor(row: Row) {
  router.push({ path: '/cms/decorations', query: { site: str(row, 'site_id'), page: str(row, 'id') } })
}
</script>

<template>
  <div class="page-wrap">
    <PageHeader
      title="页面及导航管理"
      ui-code="UI-01-16"
      description="栏目树按 PC/H5 与导航位置只读核对（栏目写接口未挂载，不做假拖拽排序）；页面支持建档、基础资料修改与装修版本流转"
    >
      <template #breadcrumb>员工 PC 后台 / 官网管理 / 页面及导航管理</template>
      <template #actions>
        <el-button :loading="loading" @click="loadAll">刷新</el-button>
        <ActionButton rule-id="page.create" label="新建页面" test-id="create-page-btn" @click="openCreate" />
      </template>
    </PageHeader>

    <ContractGapAlert :codes="['B2-FE-G03', 'B2-FE-G04']" />

    <div class="cms-layout">
      <div class="panel dir-panel">
        <div class="panel-title" style="font-size: 16px">
          <span>栏目与导航（只读树）</span>
          <el-tag size="small" type="info">{{ directories.length }} 条</el-tag>
        </div>
        <div class="query-bar" style="gap: 8px">
          <el-radio-group v-model="terminal" size="small">
            <el-radio-button value="all">全部终端</el-radio-button>
            <el-radio-button value="pc">PC</el-radio-button>
            <el-radio-button value="h5">H5</el-radio-button>
          </el-radio-group>
        </div>
        <div class="actions-row" style="margin-bottom: 10px">
          <el-select v-model="positionFilter" clearable size="small" placeholder="导航位置" style="width: 100%">
            <el-option label="顶部导航（header/top）" value="header" />
            <el-option label="底部导航（footer/bottom）" value="footer" />
          </el-select>
        </div>

        <el-tree
          v-if="dirTrees.length"
          :data="dirTrees"
          node-key="id"
          :props="{ label: 'name', children: 'children' }"
          default-expand-all
          highlight-current
          @node-click="(node: Row) => (selectedDirId = selectedDirId === str(node, 'id') ? '' : str(node, 'id'))"
        >
          <template #default="{ data }">
            <div style="display: flex; align-items: center; gap: 6px; flex-wrap: wrap; padding: 3px 0">
              <span style="font-weight: 500">{{ data.name }}</span>
              <el-tag size="small" effect="plain">{{ str(data, 'terminal') || '通用' }} / {{ str(data, 'position') || '未指定位' }}</el-tag>
              <StatusPill :value="data.enabled ? 'active' : 'disabled'" :label="data.enabled ? '启用' : '停用'" />
            </div>
          </template>
        </el-tree>
        <EmptyBlock v-else description="当前筛选下暂无栏目数据（可在数据库迁移后只读查看）" />
        <div v-if="selectedDirId" style="margin-top: 8px">
          <el-button size="small" link @click="selectedDirId = ''">清除栏目过滤</el-button>
        </div>

        <el-divider content-position="left">栏目维护（接口未挂载）</el-divider>
        <div class="actions-row">
          <el-tooltip content="栏目新建 API-01-015 未挂载（B2-FE-G03）" placement="top"><span><el-button size="small" disabled>新增栏目</el-button></span></el-tooltip>
          <el-tooltip content="栏目启停 API-01-056/057 未挂载（B2-FE-G03）" placement="top"><span><el-button size="small" disabled>启停栏目</el-button></span></el-tooltip>
          <el-tooltip content="栏目名称/链接/排序 PATCH 接口未定义（TBD-14），禁止拖拽后假保存" placement="top">
            <span><el-button size="small" disabled>编辑 / 拖拽排序</el-button></span>
          </el-tooltip>
          <el-tooltip content="栏目删除接口未定义（TBD-14）" placement="top"><span><el-button size="small" type="danger" plain disabled>删除</el-button></span></el-tooltip>
        </div>
      </div>

      <div class="panel">
        <div class="query-bar">
          <SiteSelect v-model="siteId" :sites="sites" placeholder="选择站点" />
          <el-select v-model="statusFilter" clearable placeholder="全部页面状态" class="small" style="width: 150px" @change="page = 1">
            <el-option label="草稿 draft" value="draft" />
            <el-option label="已上线 live" value="live" />
            <el-option label="已下架 offline" value="offline" />
            <el-option label="已回收 recycled" value="recycled" />
          </el-select>
          <el-input v-model="keyword" clearable placeholder="搜索标题 / 路径 / 分组" @input="page = 1" />
          <el-switch v-model="compact" active-text="紧凑行高" />
        </div>
        <ErrorBanner :error="error" @close="error = null" @retry="loadAll" />

        <el-table v-if="paged.items.length || loading" :data="paged.items" v-loading="loading" row-key="id" :size="compact ? 'small' : 'default'" style="width: 100%">
          <el-table-column prop="title" label="页面标题" min-width="150" fixed="left" show-overflow-tooltip />
          <el-table-column prop="path" label="访问路径" min-width="150" show-overflow-tooltip />
          <el-table-column label="类型" width="130">
            <template #default="{ row }">{{ enumLabel(row.kind) }} <span class="muted mono">({{ row.kind }})</span></template>
          </el-table-column>
          <el-table-column prop="group_name" label="栏目分组" min-width="110">
            <template #default="{ row }">{{ row.group_name || '—' }}</template>
          </el-table-column>
          <el-table-column label="受众" width="90">
            <template #default="{ row }">{{ row.audience === 'public' ? '公开' : row.audience }}</template>
          </el-table-column>
          <el-table-column label="状态" width="105">
            <template #default="{ row }"><StatusPill :value="row.status" :label="enumLabel(row.status)" /></template>
          </el-table-column>
          <el-table-column label="更新时间" width="170">
            <template #default="{ row }">{{ formatDateTime(str(row, 'updated_at')) }}</template>
          </el-table-column>
          <el-table-column label="操作" width="320" fixed="right">
            <template #default="{ row }">
              <div class="actions-row" style="gap: 4px">
                <ActionButton rule-id="page.update" label="编辑资料" link @click="openEdit(row)" />
                <el-button size="small" link type="primary" @click="goDecor(row)">去装修</el-button>
                <el-button size="small" link @click="openVersions(row)">版本({{ pageVersions.filter((v) => str(v, 'page_id') === str(row, 'id')).length }})</el-button>
                <el-tooltip content="页面上下架由发布批次原子驱动，手工 SM0103 接口未挂载（B2-FE-G04）" placement="top">
                  <span><el-button size="small" link disabled>手工上下架</el-button></span>
                </el-tooltip>
              </div>
            </template>
          </el-table-column>
        </el-table>
        <EmptyBlock
          v-else
          :filter-empty="Boolean(keyword || statusFilter || selectedDirId)"
          description="当前站点暂无页面，点击「新建页面」创建草稿页面。"
          :can-create="ctx.canDo('page.create')"
          create-label="新建页面"
          @clear="keyword = ''; statusFilter = ''; selectedDirId = ''"
          @create="openCreate"
        />

        <div v-if="filteredPages.length" class="pager-bar">
          <el-pagination v-model:current-page="page" v-model:page-size="pageSize" :total="filteredPages.length" :page-sizes="[20, 40, 50]" layout="total, sizes, prev, pager, next" @size-change="page = 1" />
        </div>
      </div>
    </div>

    <el-dialog v-model="createOpen" title="新建页面（API-01-030）" width="540px" style="max-width: calc(100vw - 32px)">
      <el-alert type="info" :closable="false" show-icon title="新建后为草稿 draft（audience=public 由服务端固定写入）；全站唯一生效首页须通过发布批次保证" style="margin-bottom: 14px" />
      <div v-if="createError" class="field-error-msg" role="alert">{{ createError }}</div>
      <el-form label-position="top" style="margin-top: 10px" @submit.prevent="submitCreate">
        <el-form-item label="目标站点" required>
          <el-select v-model="siteId" style="width: 100%">
            <el-option v-for="s in sites" :key="str(s, 'id')" :value="str(s, 'id')" :label="`${str(s, 'name')}（${str(s, 'code')}）`" />
          </el-select>
        </el-form-item>
        <el-form-item label="页面标题 title（≤180）" required><el-input v-model="createForm.title" maxlength="180" data-test="page-title-input" /></el-form-item>
        <el-form-item label="页面类型 kind" required>
          <el-select v-model="createForm.kind" style="width: 100%" data-test="page-kind-select">
            <el-option v-for="k in PAGE_KIND_OPTIONS" :key="k.value" :label="k.label" :value="k.value" />
          </el-select>
        </el-form-item>
        <el-form-item label="同站唯一访问路径 path（以 / 开头）" required>
          <el-input v-model="createForm.path" class="mono" maxlength="512" placeholder="如 /products" data-test="page-path-input" />
          <div v-if="createForm.kind !== 'home'" class="muted" style="font-size: 12px">提示：若将已有页面修改为已发布路径，请确认 301/302 跳转规则（SEO 跳转写接口未挂载）。</div>
        </el-form-item>
        <el-form-item label="栏目分组 group_name（可选）"><el-input v-model="createForm.group_name" maxlength="80" /></el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="createOpen = false">取消</el-button>
        <ActionButton rule-id="page.create" label="创建页面草稿" test-id="submit-page-btn" @click="submitCreate" />
      </template>
    </el-dialog>

    <el-drawer v-model="editOpen" title="修改页面基础资料（API-01-035）" size="560px">
      <VersionConflictCard :info="ctx.conflict.value" @close="ctx.conflict.value = null" />
      <div v-if="editError" class="field-error-msg" role="alert">{{ editError }}</div>
      <el-form label-position="top" style="margin-top: 10px">
        <el-form-item label="页面标题"><el-input v-model="editForm.title" maxlength="180" data-test="edit-page-title" /></el-form-item>
        <el-form-item label="访问路径"><el-input v-model="editForm.path" class="mono" maxlength="512" data-test="edit-page-path" /></el-form-item>
        <el-form-item label="栏目分组 group_name"><el-input v-model="editForm.group_name" maxlength="80" /></el-form-item>
        <el-form-item label="当前状态与受众（只读，不可直接修改）">
          <StatusPill :value="editTarget?.status" :label="enumLabel(editTarget?.status)" />
          <span class="muted" style="margin-left: 8px">audience={{ str(editTarget, 'audience') }} · row_version={{ editTarget?.row_version }}</span>
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="editOpen = false">取消</el-button>
        <ActionButton rule-id="page.update" label="保存基础资料" :loading="saving" test-id="save-page-edit-btn" @click="submitEdit" />
      </template>
    </el-drawer>

    <el-drawer v-model="versionDrawer" :title="`页面装修版本 · ${str(versionPage, 'title')}`" size="760px">
      <p class="muted" style="font-size: 13px">版本状态机 SM0106-1：draft → review → ready → published（published 由发布快照系统切换；驳回/修订按精确尾码）。</p>
      <el-table :data="currentPageVersions" size="small" border row-key="id">
        <el-table-column label="版本" width="80"><template #default="{ row }">V{{ row.revision }}</template></el-table-column>
        <el-table-column label="状态" width="105"><template #default="{ row }"><StatusPill :value="row.state" :label="enumLabel(row.state)" /></template></el-table-column>
        <el-table-column label="创建时间" width="170"><template #default="{ row }">{{ formatDateTime(str(row, 'created_at')) }}</template></el-table-column>
        <el-table-column label="操作" min-width="250">
          <template #default="{ row }">
            <TransitionActionGroup kind="page_version" :row="row" @trigger="startTransition(row, $event)" />
          </template>
        </el-table-column>
      </el-table>
      <EmptyBlock v-if="!currentPageVersions.length" description="该页面尚无装修版本，请先在「双端可视化装修」保存草稿" />
    </el-drawer>

    <el-dialog v-model="transOpen" :title="`页面版本操作 · ${transTarget?.opt.label || ''}`" width="480px">
      <p class="muted" style="font-size: 13px">动作码：<code class="mono">{{ transTarget?.opt.act }}</code>（服务端按当前状态精确匹配流转边）</p>
      <el-form label-position="top" @submit.prevent="submitTransition">
        <el-form-item label="操作原因 / 审核依据（1~500 字）" required>
          <el-input v-model="transReason" type="textarea" :rows="3" maxlength="500" show-word-limit data-test="pv-reason-input" />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="transOpen = false">取消</el-button>
        <el-button type="primary" :disabled="!transReason.trim()" data-test="pv-reason-submit" @click="submitTransition">确认提交</el-button>
      </template>
    </el-dialog>

  </div>
</template>

<style scoped>
.cms-layout {
  display: grid;
  grid-template-columns: 340px minmax(0, 1fr);
  gap: 16px;
  align-items: start;
}
@media (max-width: 1199px) {
  .cms-layout {
    grid-template-columns: 1fr;
  }
}
</style>
