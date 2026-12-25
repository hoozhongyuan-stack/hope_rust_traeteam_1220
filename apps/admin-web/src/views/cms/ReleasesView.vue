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
import { listRecords, cmsB2Api } from '@/lib/apiB2'
import { provideB2Context } from '@/composables/b2Context'
import { paginate } from '@/lib/collection'
import { enumLabel, str, type Row } from '@/lib/b2Types'
import { formatDateTime } from '@/lib/time'

const route = useRoute()
const router = useRouter()
const ctx = provideB2Context()

const sites = ref<Row[]>([])
const releases = ref<Row[]>([])
const releaseItems = ref<Row[]>([])
const versions = ref<Row[]>([])
const pages = ref<Row[]>([])
const contentVersions = ref<Row[]>([])
const loading = ref(true)
const error = ref<unknown>(null)

const siteId = ref(typeof route.query.site === 'string' ? route.query.site : '')
const page = ref(1)
const pageSize = ref(20)

const selectedVersionIds = ref<string[]>([])
const selectedContentIds = ref<string[]>([])
const includePublished = ref(false)

const confirmOpen = ref(false)
const confirmChecked = ref(false)
const publishing = ref(false)

const detailDrawer = ref(false)
const detailRelease = ref<Row | null>(null)

const restoreOpen = ref(false)
const restoreTarget = ref<Row | null>(null)
const restoreReason = ref('')
const restoring = ref(false)

const snapshotOpen = ref(false)
const snapshotHost = ref('')
const snapshotPath = ref('/')
const snapshotLoading = ref(false)
const snapshotResult = ref<Row | null>(null)
const snapshotError = ref<unknown>(null)

const currentSite = computed(() => sites.value.find((s) => str(s, 'id') === siteId.value) || null)
const siteReleases = computed(() =>
  releases.value
    .filter((r) => !siteId.value || str(r, 'site_id') === siteId.value)
    .sort((a, b) => Number(b.sequence_no || 0) - Number(a.sequence_no || 0)),
)
const pagedReleases = computed(() => paginate(siteReleases.value, page.value, pageSize.value))

const pageById = computed(() => {
  const m = new Map<string, Row>()
  pages.value.forEach((p) => m.set(str(p, 'id'), p))
  return m
})

const candidateVersions = computed(() =>
  versions.value
    .filter((v) => {
      const p = pageById.value.get(str(v, 'page_id'))
      if (!p || (siteId.value && str(p, 'site_id') !== siteId.value)) return false
      if (str(p, 'status') === 'recycled') return false
      const st = str(v, 'state')
      return includePublished.value ? st === 'ready' || st === 'published' : st === 'ready'
    })
    .sort((a, b) => Number(b.revision || 0) - Number(a.revision || 0)),
)

const selectedVersionRows = computed(() =>
  selectedVersionIds.value.map((id) => versions.value.find((v) => str(v, 'id') === id)).filter((x): x is Row => Boolean(x)),
)

const homeCount = computed(() => {
  return selectedVersionRows.value.filter((v) => str(pageById.value.get(str(v, 'page_id')), 'kind') === 'home').length
})

const releasePrecheck = computed(() => {
  if (!siteId.value) return { ok: false, error: '请先选择发布站点' }
  if (!selectedVersionIds.value.length) return { ok: false, error: '请至少勾选一个待发布候选页面版本（state=ready）' }
  if (homeCount.value > 1) return { ok: false, error: `首页冲突：当前勾选含 ${homeCount.value} 个首页（kind=home），服务端将拒绝 409 01_022_HOME，请仅保留一个生效首页。` }
  return { ok: true, error: '' }
})

const candidateContentVersions = computed(() =>
  contentVersions.value.filter((v) => str(v, 'status') === 'ready' || str(v, 'status') === 'published'),
)

const currentHomeItem = computed(() => {
  const cur = siteReleases.value.find((r) => str(r, 'status') === 'active')
  if (!cur) return '尚无线上生效批次'
  const it = releaseItems.value.find((i) => str(i, 'release_id') === str(cur, 'id') && i.is_home === true)
  return it ? str(it, 'path') : '当前生效批次未含首页路由'
})

const nextHomePath = computed(() => {
  const homeV = selectedVersionRows.value.find((v) => str(pageById.value.get(str(v, 'page_id')), 'kind') === 'home')
  return homeV ? str(pageById.value.get(str(homeV, 'page_id')), 'path') : '本次未选新首页（沿用原首页或未指定）'
})

watch(siteId, (v) => {
  page.value = 1
  selectedVersionIds.value = []
  selectedContentIds.value = []
  router.replace({ query: { ...route.query, site: v || undefined } })
  void loadSiteDetailData()
})

watch([siteId, includePublished], () => {
  selectedVersionIds.value = []
})

async function loadAll() {
  loading.value = true
  error.value = null
  try {
    await Promise.all([
      ctx.guardedLoad('cms-site', () => listRecords('cms-site'), (r) => (sites.value = r)),
      ctx.guardedLoad('cms-release', () => listRecords('cms-release'), (r) => (releases.value = r), (e) => (error.value = e)),
      ctx.guardedLoad('cms-page', () => listRecords('cms-page'), (r) => (pages.value = r)),
      ctx.guardedLoad('cms-page-version', () => listRecords('cms-page-version'), (r) => (versions.value = r)),
      ctx.guardedLoad('cms-content-version', () => listRecords('cms-content-version'), (r) => (contentVersions.value = r)),
    ])
    if (!siteId.value && sites.value.length) {
      const active = sites.value.find((s) => str(s, 'status') === 'active') || sites.value[0]
      siteId.value = str(active, 'id')
    }
    await loadSiteDetailData()
  } finally {
    loading.value = false
  }
}

async function loadSiteDetailData() {
  await ctx.guardedLoad('cms-release-item', () => listRecords('cms-release-item'), (r) => (releaseItems.value = r))
}

onMounted(loadAll)

function openDetail(row: Row) {
  detailRelease.value = row
  detailDrawer.value = true
}

function openReleaseConfirm() {
  confirmChecked.value = false
  confirmOpen.value = true
}

async function submitRelease() {
  if (!releasePrecheck.value.ok || !confirmChecked.value || publishing.value) return
  publishing.value = true
  try {
    // create_release 强制校验站点最新 row_version
    const freshSites = await listRecords('cms-site')
    const freshSite = freshSites.find((s) => str(s, 'id') === siteId.value)
    if (!freshSite) {
      ElMessage.error('目标站点不在当前可见范围内')
      return
    }
    const sid = siteId.value
    await ctx.runAction('release.create', () =>
      cmsB2Api.createRelease(sid, [...selectedVersionIds.value], [...selectedContentIds.value], Number(freshSite.row_version || 1)),
      {
        throwOnError: false,
        onSuccess: async (res) => {
          confirmOpen.value = false
          ElMessage.success(`发布批次已原子生效：${str(res, 'release_id').slice(0, 8)}…（页面版本已置 published，旧批次 replaced）`)
          selectedVersionIds.value = []
          selectedContentIds.value = []
          await loadAll()
          siteId.value = sid
        },
      },
    )
  } finally {
    publishing.value = false
  }
}

function openRestore(row: Row) {
  restoreTarget.value = row
  restoreReason.value = '恢复历史发布清单并重新生成新批次原子切换'
  restoreOpen.value = true
}

async function submitRestore() {
  const target = restoreTarget.value
  if (!target || !restoreReason.value.trim()) return
  restoring.value = true
  try {
    await ctx.runAction('release.restore', () =>
      cmsB2Api.restoreRelease(str(target, 'id'), restoreReason.value.trim(), Number(target.row_version || 1)),
      {
        onSuccess: async (res) => {
          restoreOpen.value = false
          ElMessage.success(`恢复已生成新发布批次：${str(res, 'release_id').slice(0, 8)}…（历史批次未覆盖）`)
          await loadAll()
        },
      },
    )
  } finally {
    restoring.value = false
  }
}

function openSnapshot() {
  snapshotHost.value = ''
  snapshotPath.value = nextHomePath.value.startsWith('/') ? nextHomePath.value : '/'
  snapshotResult.value = null
  snapshotError.value = null
  snapshotOpen.value = true
}

async function runSnapshot() {
  if (!snapshotHost.value.trim()) {
    ElMessage.warning('请输入已验证域名 host（在「域名与访问策略」中核验状态）')
    return
  }
  snapshotLoading.value = true
  snapshotError.value = null
  try {
    snapshotResult.value = await cmsB2Api.renderPublic(snapshotHost.value.trim(), snapshotPath.value || '/', 'pc')
  } catch (err) {
    snapshotResult.value = null
    snapshotError.value = err
  } finally {
    snapshotLoading.value = false
  }
}

function detailItems(id: string) {
  return releaseItems.value.filter((i) => str(i, 'release_id') === id)
}
</script>

<template>
  <div class="page-wrap">
    <PageHeader
      title="发布与恢复"
      ui-code="UI-01-24"
      description="创建发布批次原子切换站点 published_id（旧批次自动 replaced）；恢复历史按原清单生成新批次并记录 rollback_id，不覆盖历史"
    >
      <template #breadcrumb>员工 PC 后台 / 官网管理 / 发布与恢复</template>
      <template #actions>
        <SiteSelect v-model="siteId" :sites="sites" />
        <el-button :loading="loading" @click="loadAll">刷新</el-button>
        <el-button @click="openSnapshot">线上快照核对</el-button>
        <el-button @click="router.push('/cms/decorations')">去装修提审</el-button>
      </template>
    </PageHeader>

    <ContractGapAlert :codes="['B2-FE-G06', 'B2-FE-G15']" />

    <!-- 候选发布区 -->
    <div class="panel" data-test="release-candidate-panel">
      <div class="panel-title">
        <span>候选版本集合（当前站点：{{ currentSite?.name || '未选择' }}）</span>
        <div class="actions-row">
          <el-checkbox v-model="includePublished" size="small">同时显示已发布历史版本（可重新纳入快照）</el-checkbox>
          <ActionButton
            rule-id="release.create"
            label="核对变更并创建发布批次"
            :disabled-reason="!releasePrecheck.ok ? releasePrecheck.error : ''"
            test-id="open-release-confirm"
            @click="openReleaseConfirm"
          />
        </div>
      </div>

      <el-alert v-if="releasePrecheck.error" type="warning" :closable="false" show-icon :title="releasePrecheck.error" style="margin-bottom: 12px" data-test="release-precheck-warning" />

      <div class="query-bar" style="margin-bottom: 8px">
        <span style="font-size: 13px; font-weight: 600">可发布页面版本（state=ready / published）：</span>
        <el-button size="small" link @click="selectedVersionIds = []">清空勾选</el-button>
      </div>
      <div class="query-bar" style="margin-bottom: 8px">
        <span data-test="scheduled-release-input" style="display: inline-flex">
          <el-date-picker model-value="" type="datetime" disabled placeholder="定时发布时间（顺延未开放）" style="width: 240px" />
        </span>
        <span class="muted" style="font-size: 12px">定时发布时间选择器禁用：服务端定时调度 Worker 未启用（TECH §14.5 顺延 B3/B4），当前固定即时原子生效。</span>
      </div>

      <el-checkbox-group v-model="selectedVersionIds" data-test="release-version-checkboxes">
        <div class="candidate-list">
          <div v-for="v in candidateVersions" :key="str(v, 'id')" class="candidate-item">
            <el-checkbox :value="str(v, 'id')">
              <strong>{{ str(pageById.get(str(v, 'page_id')), 'title') }}</strong>
              <span class="mono muted" style="margin-left: 8px">{{ str(pageById.get(str(v, 'page_id')), 'path') }}</span>
            </el-checkbox>
            <div class="actions-row" style="gap: 6px">
              <el-tag v-if="str(pageById.get(str(v, 'page_id')), 'kind') === 'home'" size="small" type="warning">首页</el-tag>
              <el-tag size="small" type="info">V{{ v.revision }}</el-tag>
              <StatusPill :value="v.state" :label="enumLabel(v.state)" />
            </div>
          </div>
        </div>
      </el-checkbox-group>
      <EmptyBlock v-if="!candidateVersions.length" description="当前没有处于 ready（待发布）状态的页面版本。请先在「双端可视化装修」保存草稿，再执行「提审 → 通过」使版本进入 ready。" />

      <el-divider content-position="left">可选内容版本（cms_content_version，对应请求参数 content_ids）</el-divider>
      <p class="muted" style="font-size: 12px; margin-bottom: 8px">
        注意 B2-FE-G06：后端 create_release 从 cms_content_version 查询 content_ids 并将所选版本状态置 published，但不生成额外 cms_release_item 路由项。
      </p>
      <el-select v-model="selectedContentIds" multiple filterable collapse-tags style="width: 100%; max-width: 720px" placeholder="选择 ready/published 内容版本（可选）">
        <el-option v-for="cv in candidateContentVersions" :key="str(cv, 'id')" :value="str(cv, 'id')" :label="`V${cv.revision} · ${str(cv, 'title')}（${cv.status}）`" />
      </el-select>
    </div>

    <!-- 时间线 -->
    <div class="panel">
      <div class="panel-title">
        <span>发布批次时间线（共 {{ siteReleases.length }} 个批次）</span>
        <span class="mono muted" style="font-size: 12px">站点 published_id：{{ str(currentSite, 'published_id') || '尚未发布' }}</span>
      </div>
      <ErrorBanner :error="error" @close="error = null" @retry="loadAll" />

      <el-table v-if="pagedReleases.items.length || loading" :data="pagedReleases.items" v-loading="loading" row-key="id">
        <el-table-column label="批次" width="110"><template #default="{ row }">#{{ row.sequence_no }}</template></el-table-column>
        <el-table-column label="状态" width="120">
          <template #default="{ row }">
            <StatusPill :value="row.status" :label="enumLabel(row.status)" />
            <el-tag v-if="str(row, 'id') === str(currentSite, 'published_id')" size="small" type="success" style="margin-left: 4px">当前指针</el-tag>
          </template>
        </el-table-column>
        <el-table-column label="快照页面数" width="110"><template #default="{ row }">{{ detailItems(str(row, 'id')).length || '—' }}</template></el-table-column>
        <el-table-column label="恢复来源 rollback_id" min-width="160">
          <template #default="{ row }">
            <span v-if="row.rollback_id" class="mono" style="color: #b26a00">恢复自 {{ row.rollback_id.slice(0, 8) }}…</span>
            <span v-else class="muted">常规发布</span>
          </template>
        </el-table-column>
        <el-table-column label="发布时间" min-width="170"><template #default="{ row }">{{ formatDateTime(str(row, 'published_at')) }}</template></el-table-column>
        <el-table-column label="操作" width="240" fixed="right">
          <template #default="{ row }">
            <div class="actions-row">
              <el-button size="small" link type="primary" @click="openDetail(row)">清单明细</el-button>
              <ActionButton
                rule-id="release.restore"
                label="恢复此版本"
                plain
                :disabled-reason="row.status === 'cancelled' || row.status === 'failed' ? '已取消或失败的批次不可恢复（服务端 409 01_023_RESTORE）' : ''"
                @click="openRestore(row)"
              />
            </div>
          </template>
        </el-table-column>
      </el-table>
      <EmptyBlock v-else description="该站点尚无发布批次。审核通过后勾选候选版本创建首个发布批次。" />
      <div v-if="siteReleases.length" class="pager-bar">
        <el-pagination v-model:current-page="page" v-model:page-size="pageSize" :total="siteReleases.length" :page-sizes="[20, 40, 50]" layout="total, sizes, prev, pager, next" />
      </div>
    </div>

    <!-- 发布确认弹窗 -->
    <el-dialog v-model="confirmOpen" title="发布确认 · 变更预览与原子切换说明" width="680px" style="max-width: calc(100vw - 32px)" data-test="release-confirm-dialog">
      <el-descriptions :column="1" border>
        <el-descriptions-item label="目标站点">{{ currentSite?.name }}（{{ currentSite?.code }}）</el-descriptions-item>
        <el-descriptions-item label="变更页面版本数">{{ selectedVersionIds.length }} 个；附带内容版本数 {{ selectedContentIds.length }} 个</el-descriptions-item>
        <el-descriptions-item label="首页变更前后">
          <div>变更前线上首页：<code>{{ currentHomeItem }}</code></div>
          <div>本次候选首页：<code>{{ nextHomePath }}</code>（{{ homeCount === 0 ? '本次无首页候选' : '首页唯一校验通过' }}）</div>
        </el-descriptions-item>
        <el-descriptions-item label="受影响路径">
          <div class="actions-row" style="gap: 6px">
            <el-tag v-for="v in selectedVersionRows" :key="str(v, 'id')" size="small">{{ str(pageById.get(str(v, 'page_id')), 'path') }}</el-tag>
          </div>
        </el-descriptions-item>
        <el-descriptions-item label="审核状态检查">全部已选页面版本均为服务端 state=ready/published（未审核草稿未进入候选列表，服务端仍会二次校验 01_022_RELEASE）。</el-descriptions-item>
        <el-descriptions-item label="跨站引用与快照原子性">由服务端短事务锁定站点与页面版本：新批次 active → 旧批次 replaced → 站点 published_id 切换；若事务失败整体回滚，线上仍保留原批次快照。</el-descriptions-item>
        <el-descriptions-item label="生效时机"><el-tag type="warning" size="small">立即生效（服务端忽略定时调度，B2-FE-G15）</el-tag></el-descriptions-item>
      </el-descriptions>

      <div style="margin-top: 14px">
        <el-checkbox v-model="confirmChecked" data-test="release-confirm-checkbox">我已核对变更页面数、受影响路径与首页切换，确认立即发布到线上快照</el-checkbox>
      </div>
      <template #footer>
        <el-button :disabled="publishing" @click="confirmOpen = false">取消</el-button>
        <ActionButton rule-id="release.create" label="确认立即原子发布" :loading="publishing" :disabled-reason="!confirmChecked ? '请先勾选确认变更清单' : ''" test-id="submit-release-btn" @click="submitRelease" />
      </template>
    </el-dialog>

    <!-- 恢复弹窗 -->
    <el-dialog v-model="restoreOpen" title="恢复历史版本（API-01-023 新建批次恢复）" width="520px">
      <el-alert type="warning" :closable="false" show-icon title="恢复不是覆盖历史快照" description="服务端按所选历史批次的发布清单重新生成一个新批次（rollback_id 指向所选批次）并原子切换；当前生效批次将标记 replaced，原始历史永久保留。" style="margin-bottom: 12px" />
      <p class="mono" style="font-size: 12px">历史批次：#{{ restoreTarget?.sequence_no }} · {{ restoreTarget?.id }}</p>
      <el-form label-position="top" @submit.prevent="submitRestore">
        <el-form-item label="恢复原因（1~500 字）" required>
          <el-input v-model="restoreReason" type="textarea" :rows="3" maxlength="500" data-test="restore-reason" />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="restoreOpen = false">取消</el-button>
        <ActionButton rule-id="release.restore" label="确认恢复并生成新批次" :loading="restoring" :disabled-reason="!restoreReason.trim() ? '请填写恢复原因' : ''" test-id="submit-restore-btn" @click="submitRestore" />
      </template>
    </el-dialog>

    <!-- 批次清单明细 -->
    <el-drawer v-model="detailDrawer" :title="`发布路由清单 · 批次 #${str(detailRelease, 'sequence_no')}`" size="760px">
      <el-table :data="detailItems(str(detailRelease, 'id'))" size="small" border row-key="id">
        <el-table-column prop="path" label="路由路径" min-width="150" />
        <el-table-column label="首页" width="70"><template #default="{ row }">{{ row.is_home ? '是' : '否' }}</template></el-table-column>
        <el-table-column label="页面版本 ID" min-width="160"><template #default="{ row }"><span class="mono">{{ row.page_version_id || '—' }}</span></template></el-table-column>
        <el-table-column label="撤权状态" width="110"><template #default="{ row }">{{ row.revoked_at ? '已撤权' : '有效' }}</template></el-table-column>
      </el-table>
      <EmptyBlock v-if="!detailItems(str(detailRelease, 'id')).length" description="该批次无 cms_release_item 记录（或已被权限裁剪）" />
    </el-drawer>

    <!-- 快照核对 -->
    <el-dialog v-model="snapshotOpen" title="发布后线上快照回读核对（API-01-001）" width="720px">
      <p class="muted" style="font-size: 13px">提示：站点须为 active 运行态且域名 verify_state=verified 才能通过公开渲染接口读取；草稿站点发布批次虽生成快照，公开入口仍须先启用站点与验证域名。</p>
      <div class="query-bar">
        <el-input v-model="snapshotHost" placeholder="已验证域名 host" style="width: 260px" />
        <el-input v-model="snapshotPath" placeholder="/" style="width: 160px" />
        <el-button type="primary" :loading="snapshotLoading" @click="runSnapshot">回读线上快照</el-button>
      </div>
      <ErrorBanner :error="snapshotError" title="公开渲染未返回快照（检查域名核验、站点运行状态与发布路径）" @close="snapshotError = null" />
      <pre v-if="snapshotResult" class="diff-box mono" style="max-height: 380px; white-space: pre-wrap">{{ JSON.stringify(snapshotResult, null, 2) }}</pre>
    </el-dialog>
  </div>
</template>

<style scoped>
.candidate-list {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(330px, 1fr));
  gap: 10px;
  margin-bottom: 12px;
}
.candidate-item {
  border: 1px solid var(--color-border);
  border-radius: 8px;
  padding: 8px 12px;
  display: flex;
  flex-direction: column;
  gap: 4px;
  background: #fafcff;
}
</style>
