<script setup lang="ts">
import { computed, onMounted, reactive, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { ElMessage } from 'element-plus'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import ErrorBanner from '@/components/ErrorBanner.vue'
import ActionButton from '@/components/b2/ActionButton.vue'
import ContractGapAlert from '@/components/b2/ContractGapAlert.vue'
import SiteSelect from '@/components/b2/SiteSelect.vue'
import TransitionActionGroup from '@/components/b2/TransitionActionGroup.vue'
import VersionConflictCard from '@/components/b2/VersionConflictCard.vue'
import DecorBlockPreview from '@/components/b2/DecorBlockPreview.vue'
import { listRecords, cmsB2Api } from '@/lib/apiB2'
import { provideB2Context } from '@/composables/b2Context'
import {
  DECOR_COMPONENTS,
  PAGE_KIND_OPTIONS,
  SITE_THEMES,
  createDefaultBlock,
  contrastRatioHex,
  normalizeBlock,
  type RowBlock,
} from '@/lib/b2Catalog'
import type { TransitionOption } from '@/lib/b2Logic'
import { containsUnsafeMarkup } from '@/lib/b2Permissions'
import { asRow, enumLabel, str, type Row } from '@/lib/b2Types'
import { formatDateTime } from '@/lib/time'

const route = useRoute()
const router = useRouter()
const ctx = provideB2Context()

const sites = ref<Row[]>([])
const pages = ref<Row[]>([])
const versions = ref<Row[]>([])
const loading = ref(true)
const saving = ref(false)
const loadError = ref<unknown>(null)

const siteId = ref(typeof route.query.site === 'string' ? route.query.site : '')
const pageId = ref(typeof route.query.page === 'string' ? route.query.page : '')
const terminal = ref<'pc' | 'h5'>('pc')
const zoom = ref(100)
const selectedTheme = ref('深蓝科技')
const selectedIndex = ref(-1)
const blocks = ref<RowBlock[]>([])
const loadedVersionId = ref('')

const pageTitle = ref('新页面草稿')
const pagePath = ref('')
const pageKind = ref('page')
const seoTitle = ref('')
const seoDesc = ref('')
const seoIndexable = ref(true)
const baselineJson = ref('')

// 撤销 / 重做栈
const historyPast = ref<string[]>([])
const historyFuture = ref<string[]>([])

const newPropKey = ref('')
const newPropValue = ref('')
const transTarget = ref<{ row: Row; opt: TransitionOption } | null>(null)
const transOpen = ref(false)
const transReason = ref('')
const jsonDrawer = ref(false)
const jsonViewRow = ref<Row | null>(null)

const previewOpen = ref(false)
const previewHost = ref('')
const previewResult = ref<Row | null>(null)
const previewError = ref<unknown>(null)
const previewLoading = ref(false)

const sitePages = computed(() => pages.value.filter((p) => !siteId.value || str(p, 'site_id') === siteId.value))
const selectedPage = computed(() => pages.value.find((p) => str(p, 'id') === pageId.value) || null)
const currentSite = computed(() => sites.value.find((s) => str(s, 'id') === siteId.value) || null)
const theme = computed(() => SITE_THEMES.find((t) => t.name === selectedTheme.value) || SITE_THEMES[0])
const selectedBlock = computed(() => blocks.value[selectedIndex.value] || null)
const contrastRatio = computed(() => contrastRatioHex(theme.value.title, theme.value.bg))
const contrastOk = computed(() => contrastRatio.value >= 4.5)

const pageVersions = computed(() =>
  versions.value
    .filter((v) => str(v, 'page_id') === pageId.value)
    .sort((a, b) => Number(b.revision || 0) - Number(a.revision || 0)),
)

function snapshotState(): string {
  return JSON.stringify({ blocks: blocks.value, pageTitle: pageTitle.value, pagePath: pagePath.value, pageKind: pageKind.value, seo: seoOf() })
}

const dirtyCount = computed(() => {
  if (!baselineJson.value) return blocks.value.length
  return snapshotState() !== baselineJson.value ? Math.max(1, blocks.value.length) : 0
})

function seoOf(): Row {
  return { title: seoTitle.value, description: seoDesc.value, indexable: seoIndexable.value }
}

function applySnapshot(json: string, trackHistory = true) {
  if (trackHistory) {
    historyPast.value.push(snapshotState())
    if (historyPast.value.length > 40) historyPast.value.shift()
    historyFuture.value = []
  }
  const parsed = JSON.parse(json) as { blocks: RowBlock[]; pageTitle?: string; pagePath?: string; pageKind?: string; seo?: Row }
  blocks.value = parsed.blocks
  if (parsed.pageTitle !== undefined) pageTitle.value = parsed.pageTitle
  if (parsed.pagePath !== undefined) pagePath.value = parsed.pagePath
  if (parsed.pageKind !== undefined) pageKind.value = parsed.pageKind
  if (parsed.seo) {
    seoTitle.value = String(parsed.seo.title || '')
    seoDesc.value = String(parsed.seo.description || '')
    seoIndexable.value = parsed.seo.indexable !== false
  }
}

function markStateChanged(mutate: () => void) {
  const before = snapshotState()
  mutate()
  historyPast.value.push(before)
  if (historyPast.value.length > 40) historyPast.value.shift()
  historyFuture.value = []
}

function undo() {
  const prev = historyPast.value.pop()
  if (!prev) return
  historyFuture.value.push(snapshotState())
  applySnapshot(prev, false)
}

function redo() {
  const next = historyFuture.value.pop()
  if (!next) return
  historyPast.value.push(snapshotState())
  applySnapshot(next, false)
}

async function loadAll() {
  loading.value = true
  loadError.value = null
  try {
    await Promise.all([
      ctx.guardedLoad('cms-site', () => listRecords('cms-site'), (r) => (sites.value = r)),
      ctx.guardedLoad('cms-page', () => listRecords('cms-page'), (r) => (pages.value = r)),
      ctx.guardedLoad('cms-page-version', () => listRecords('cms-page-version'), (r) => (versions.value = r)),
    ])
    if (!siteId.value && sites.value.length) siteId.value = str(sites.value[0], 'id')
    if (!pageId.value && sitePages.value.length) {
      const home = sitePages.value.find((p) => str(p, 'kind') === 'home')
      pageId.value = str(home || sitePages.value[0], 'id')
    }
    resetFromPage()
  } finally {
    loading.value = false
  }
}

function resetFromPage() {
  const p = selectedPage.value
  pageTitle.value = p ? str(p, 'title') : '新页面草稿'
  pagePath.value = p ? str(p, 'path') : pagePath.value || '/draft-preview'
  pageKind.value = p ? str(p, 'kind') : pagePath.value === '/' ? 'home' : 'page'
  blocks.value = []
  loadedVersionId.value = ''
  const pv = pageVersions.value[0]
  if (pv) {
    const mapped: RowBlock[] = []
    for (const item of Array.isArray(pv.layout) ? pv.layout : []) {
      const nb = normalizeBlock(item)
      if (nb) mapped.push(nb)
    }
    blocks.value = mapped
    loadedVersionId.value = str(pv, 'id')
    const seo = asRow(pv.seo)
    seoTitle.value = String(seo.title || '')
    seoDesc.value = String(seo.description || '')
    seoIndexable.value = seo.indexable !== false
  }
  baselineJson.value = snapshotState()
  historyPast.value = []
  historyFuture.value = []
  selectedIndex.value = blocks.value.length ? 0 : -1
}

watch(siteId, (val, old) => {
  router.replace({ query: { ...route.query, site: val || undefined, page: pageId.value || undefined } })
  if (val !== old && sites.value.length) {
    pageId.value = sitePages.value.length ? str(sitePages.value[0], 'id') : ''
    resetFromPage()
  }
})

watch(pageId, (val, old) => {
  if (val !== old) {
    router.replace({ query: { ...route.query, site: siteId.value || undefined, page: val || undefined } })
    resetFromPage()
  }
})

onMounted(loadAll)

function loadVersionIntoCanvas(v: Row, silent = false) {
  const rawLayout = Array.isArray(v.layout) ? v.layout : []
  const mapped: RowBlock[] = []
  for (const item of rawLayout) {
    const nb = normalizeBlock(item)
    if (nb) mapped.push(nb)
  }
  markStateChanged(() => {
    blocks.value = mapped
    const seo = asRow(v.seo)
    if (Object.keys(seo).length) {
      seoTitle.value = String(seo.title || '')
      seoDesc.value = String(seo.description || '')
      seoIndexable.value = seo.indexable !== false
    }
  })
  loadedVersionId.value = str(v, 'id')
  selectedIndex.value = mapped.length ? 0 : -1
  if (!silent) {
    ElMessage.success(`已只读载入 V${v.revision}（${enumLabel(v.state)}）组件树到画布（读取不改变服务端状态）`)
  }
}

function addComponent(component: string) {
  markStateChanged(() => {
    blocks.value.push(createDefaultBlock(component))
  })
  selectedIndex.value = blocks.value.length - 1
}

function moveBlock(index: number, delta: number) {
  const target = index + delta
  if (index < 0 || target < 0 || target >= blocks.value.length) return
  if (blocks.value[index].locked || blocks.value[target].locked) {
    ElMessage.warning('相邻组件或当前组件已锁定，请先解锁再调整顺序')
    return
  }
  markStateChanged(() => {
    const arr = [...blocks.value]
    const [item] = arr.splice(index, 1)
    arr.splice(target, 0, item)
    blocks.value = arr
  })
  selectedIndex.value = target
}

function duplicateBlock(index: number) {
  const b = blocks.value[index]
  if (!b) return
  markStateChanged(() => {
    blocks.value.splice(index + 1, 0, JSON.parse(JSON.stringify({ ...b, locked: false })))
  })
  selectedIndex.value = index + 1
}

function removeBlock(index: number) {
  if (blocks.value[index]?.locked) {
    ElMessage.warning('组件已锁定，请先解锁再删除')
    return
  }
  markStateChanged(() => {
    blocks.value.splice(index, 1)
  })
  selectedIndex.value = Math.min(selectedIndex.value, blocks.value.length - 1)
}

function toggleLock(index: number) {
  markStateChanged(() => {
    blocks.value[index].locked = !blocks.value[index].locked
  })
}

function addCustomProp() {
  if (!selectedBlock.value) return
  const k = newPropKey.value.trim()
  if (!/^[a-zA-Z][a-zA-Z0-9]{0,31}$/.test(k) || (k.toLowerCase().startsWith('on') && k.length > 2)) {
    ElMessage.warning('属性名须为字母开头的字母数字（且禁止 on* 事件处理器属性）')
    return
  }
  markStateChanged(() => {
    selectedBlock.value!.props[k] = newPropValue.value
  })
  newPropKey.value = ''
  newPropValue.value = ''
}

const layoutPayload = computed(() =>
  blocks.value.map((b) => ({
    component: b.component,
    revision: b.revision || 1,
    props: { ...b.props },
  })),
)

async function saveDraft() {
  if (!siteId.value) {
    ElMessage.warning('请先选择目标站点')
    return
  }
  if (!pageTitle.value.trim() || !pagePath.value.startsWith('/')) {
    ElMessage.warning('页面标题必填且访问路径须以 / 开头')
    return
  }
  if (containsUnsafeMarkup(layoutPayload.value) || containsUnsafeMarkup(seoOf())) {
    ElMessage.warning('组件属性或 SEO 中含 <script>、javascript: 或 on* 事件属性，已拦截保存（AGENTS §8）')
    return
  }
  if (!contrastOk.value) {
    ElMessage.error('当前主题标题/背景对比度低于 4.5:1，按 UI 规范修正前阻止保存发布候选（请切换合规模板）')
    return
  }

  saving.value = true
  try {
    // 重新拉取站点最新 row_version（save_page_version 的 If-Match 对比站点版本）
    const freshSites = await listRecords('cms-site').catch(() => sites.value)
    const siteRow = freshSites.find((s) => str(s, 'id') === siteId.value) || currentSite.value || {}
    const siteVersion = Number(siteRow.row_version || 1)
    await ctx.runAction(
      'decoration.save',
      () =>
        cmsB2Api.savePageVersion(
          siteId.value,
          {
            ...(pageId.value ? { page_id: pageId.value } : {}),
            title: pageTitle.value.trim(),
            path: pagePath.value.trim(),
            kind: pageKind.value,
            layout: layoutPayload.value,
            seo: seoOf(),
          },
          siteVersion,
        ),
      {
        localBody: { layout: layoutPayload.value, seo: seoOf() },
        latestLoader: () => listRecords('cms-site').then((rows) => rows.find((s) => str(s, 'id') === siteId.value) || {}),
        onSuccess: async (res) => {
          ElMessage.success(`装修草稿已保存：V${String(res.revision || '')}（不覆盖线上发布快照）`)
          pageId.value = str(res, 'page_id') || pageId.value
          await loadAll()
          baselineJson.value = snapshotState()
        },
      },
    )
  } finally {
    saving.value = false
  }
}

function startVersionTransition(row: Row, opt: TransitionOption) {
  transTarget.value = { row, opt }
  transReason.value = opt.reasonDefault
  transOpen.value = true
}

async function submitVersionTransition() {
  if (!transTarget.value || !transReason.value.trim()) return
  const { row, opt } = transTarget.value
  await ctx.runTransition(opt.ruleId, {
  resource: 'cms-page-version',
  id: str(row, 'id'),
  row: row,
  send: (v: number) => cmsB2Api.cmsAction('cms-page-version', str(row, 'id'), opt.act, { reason: transReason.value.trim() }, v),
  onSuccess: async () => {
        transOpen.value = false
        await loadAll()
      },
})
}

function openOnlinePreview() {
  previewResult.value = null
  previewError.value = null
  previewHost.value = ''
  previewOpen.value = true
}

async function runOnlinePreview() {
  if (!previewHost.value.trim()) {
    ElMessage.warning('请填入本站已验证主域 host')
    return
  }
  previewLoading.value = true
  previewError.value = null
  try {
    previewResult.value = await cmsB2Api.renderPublic(previewHost.value.trim(), pagePath.value || '/', terminal.value)
  } catch (err) {
    previewResult.value = null
    previewError.value = err
  } finally {
    previewLoading.value = false
  }
}
</script>

<template>
  <div class="page-wrap deco-page" v-loading="loading">
    <PageHeader
      title="双端可视化装修"
      ui-code="UI-01-17"
      description="三栏组件树 / 可缩放 PC-H5 实时画布 / 属性面板；键盘「上移/下移」可替代拖拽；草稿保存不覆盖线上快照；对比度不足阻止保存发布候选"
    >
      <template #breadcrumb>员工 PC 后台 / 官网管理 / 双端可视化装修</template>
      <template #actions>
        <el-button :disabled="!historyPast.length" size="small" data-test="deco-undo" @click="undo">撤销</el-button>
        <el-button :disabled="!historyFuture.length" size="small" data-test="deco-redo" @click="redo">重做</el-button>
        <el-button size="small" @click="openOnlinePreview">线上快照预览</el-button>
        <ActionButton
          rule-id="decoration.save"
          label="保存装修草稿"
          :loading="saving"
          :disabled-reason="!contrastOk ? '主题文字/背景对比度低于 4.5:1，须先修正' : ''"
          test-id="deco-save-btn"
          @click="saveDraft"
        />
      </template>
    </PageHeader>

    <ContractGapAlert :codes="['B2-FE-G05', 'B2-FE-G09', 'B2-FE-G10']" />

    <!-- 顶部工作台状态栏 -->
    <div class="panel deco-statusbar" data-test="deco-statusbar">
      <div class="actions-row">
        <el-radio-group v-model="terminal" size="small" data-test="deco-terminal">
          <el-radio-button value="pc">PC 画布</el-radio-button>
          <el-radio-button value="h5">H5 画布</el-radio-button>
        </el-radio-group>
        <SiteSelect v-model="siteId" :sites="sites" />
        <el-select v-model="pageId" placeholder="选择已有页面（或下方新建路由草稿）" filterable style="min-width: 230px" data-test="deco-page-select">
          <el-option v-for="p in sitePages" :key="str(p, 'id')" :value="str(p, 'id')" :label="`${str(p, 'title')}（${str(p, 'path')}）`" />
        </el-select>
        <el-tag type="info" effect="plain">画布缩放 {{ zoom }}%</el-tag>
        <el-slider v-model="zoom" :min="60" :max="110" style="width: 120px" />
      </div>
      <div class="actions-row">
        <span>未保存变更：<el-tag size="small" :type="dirtyCount ? 'warning' : 'success'" data-test="deco-dirty-count">{{ dirtyCount }} 处</el-tag></span>
        <el-tag size="small" type="primary" effect="plain">对比度 {{ contrastRatio.toFixed(2) }}:1 {{ contrastOk ? '达标' : '不足（阻止保存）' }}</el-tag>
      </div>
    </div>

    <ErrorBanner :error="loadError" @close="loadError = null" @retry="loadAll" />

    <!-- 三栏工作区 -->
    <div class="deco-workbench">
      <!-- 左：组件库 + 结构树 -->
      <div class="panel deco-left">
        <div class="panel-title" style="font-size: 15px">组件库（点击添加）</div>
        <div class="palette">
          <button
            v-for="d in DECOR_COMPONENTS"
            :key="d.component"
            type="button"
            class="palette-item"
            :data-test="`add-comp-${d.component}`"
            @click="addComponent(d.component)"
          >
            <strong>{{ d.label }}</strong>
            <span class="muted">{{ d.description }}</span>
          </button>
        </div>

        <el-divider content-position="left">页面结构树（{{ blocks.length }}）</el-divider>
        <div v-if="!blocks.length" class="muted" style="font-size: 13px">尚未添加组件。点击上方组件库添加，或从下方历史版本载入画布。</div>
        <div v-for="(b, idx) in blocks" :key="`${b.component}-${idx}`" :class="['tree-row', { selected: selectedIndex === idx }]" @click="selectedIndex = idx">
          <div style="flex: 1; min-width: 0">
            <div style="font-weight: 600; font-size: 13px">
              <span class="muted mono">#{{ idx + 1 }}</span> {{ DECOR_COMPONENTS.find((d) => d.component === b.component)?.label || b.component }}
              <el-tag v-if="b.locked" size="small" type="info">已锁定</el-tag>
            </div>
            <div class="muted" style="font-size: 11px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis">{{ b.props.title || b.props.text || b.component }}</div>
          </div>
          <div class="actions-row" style="gap: 2px" @click.stop>
            <el-button size="small" link :disabled="idx === 0 || b.locked" :aria-label="`上移 ${b.component}`" data-test="comp-move-up" @click="moveBlock(idx, -1)">↑</el-button>
            <el-button size="small" link :disabled="idx === blocks.length - 1 || b.locked" :aria-label="`下移 ${b.component}`" data-test="comp-move-down" @click="moveBlock(idx, 1)">↓</el-button>
          </div>
        </div>
      </div>

      <!-- 中：画布 -->
      <div class="deco-center">
        <div class="canvas-stage">
          <div
            class="canvas-frame"
            :style="{ width: terminal === 'h5' ? '375px' : `${Math.min(1200, Math.round(zoom * 9))}px`, transform: terminal === 'pc' ? `scale(${zoom / 100})` : 'none', transformOrigin: 'top center' }"
            data-test="deco-canvas"
          >
            <div class="mock-nav" :style="{ background: theme.bg, color: theme.title }">
              <span style="font-weight: 700">{{ currentSite?.name || '品牌官网预览' }}</span>
              <span style="font-size: 12px; opacity: 0.8">首页 · 产品 · 案例 · 咨询</span>
            </div>
            <div v-for="(b, idx) in blocks" :key="idx" :class="['canvas-block-wrap', { active: selectedIndex === idx }]" style="cursor: pointer" @click="selectedIndex = idx">
              <DecorBlockPreview :block="b" :theme="theme" :compact="terminal === 'h5'" />
            </div>
            <div v-if="!blocks.length" class="empty-canvas">画布为空 · 点击左侧组件添加区块，或选择下方已有版本「载入画布」</div>
          </div>
        </div>
        <p class="muted" style="font-size: 12px; margin-top: 8px">
          预览安全说明：画布全部使用 Vue 文本插值转义渲染，不使用 v-html；链接仅允许本站 / 路径。已保存草稿不改变线上发布快照。
        </p>
      </div>

      <!-- 右：属性面板 -->
      <div class="panel deco-right">
        <div class="panel-title" style="font-size: 15px">页面与 SEO</div>
        <el-form label-position="top" size="small" @submit.prevent>
          <el-form-item label="页面标题 title"><el-input v-model="pageTitle" /></el-form-item>
          <el-form-item label="访问路径 path"><el-input v-model="pagePath" class="mono" placeholder="/about" /></el-form-item>
          <el-form-item label="页面类型 kind">
            <el-select v-model="pageKind" style="width: 100%">
              <el-option v-for="k in PAGE_KIND_OPTIONS" :key="k.value" :label="k.label" :value="k.value" />
            </el-select>
          </el-form-item>
          <el-form-item label="主题模板（6 套内置）">
            <el-select v-model="selectedTheme" style="width: 100%" data-test="deco-theme-select">
              <el-option v-for="t in SITE_THEMES" :key="t.name" :label="t.name" :value="t.name" />
            </el-select>
          </el-form-item>
          <el-form-item label="SEO 标题"><el-input v-model="seoTitle" /></el-form-item>
          <el-form-item label="SEO 描述"><el-input v-model="seoDesc" type="textarea" :rows="2" /></el-form-item>
          <el-checkbox v-model="seoIndexable">允许收录 indexable</el-checkbox>
        </el-form>

        <template v-if="selectedBlock">
          <el-divider content-position="left">选中组件属性</el-divider>
          <div class="actions-row" style="margin-bottom: 10px">
            <el-button size="small" :disabled="selectedIndex <= 0" @click="moveBlock(selectedIndex, -1)">键盘替代：上移</el-button>
            <el-button size="small" :disabled="selectedIndex >= blocks.length - 1" @click="moveBlock(selectedIndex, 1)">下移</el-button>
            <el-button size="small" data-test="comp-duplicate" @click="duplicateBlock(selectedIndex)">复制</el-button>
            <el-button size="small" @click="toggleLock(selectedIndex)">{{ selectedBlock.locked ? '解锁' : '锁定' }}</el-button>
            <el-button size="small" type="danger" plain :disabled="selectedBlock.locked" @click="removeBlock(selectedIndex)">移除</el-button>
          </div>
          <el-form label-position="top" size="small" @submit.prevent>
            <el-form-item v-for="(val, key) in selectedBlock.props" :key="String(key)" :label="String(key)">
              <el-input v-model="selectedBlock.props[String(key)]" :disabled="selectedBlock.locked" :data-test="`prop-${String(key)}`" />
            </el-form-item>
          </el-form>
          <div class="muted" style="font-size: 12px; margin: 8px 0">新增自定义文本属性（禁 on* 与脚本）：</div>
          <div class="actions-row">
            <el-input v-model="newPropKey" size="small" placeholder="属性名如 subtitle" style="width: 120px" />
            <el-input v-model="newPropValue" size="small" placeholder="值" style="flex: 1" />
            <el-button size="small" @click="addCustomProp">添加</el-button>
          </div>
        </template>
      </div>
    </div>

    <!-- 历史版本 -->
    <div class="panel">
      <div class="panel-title">
        <span>页面装修版本列表（SM0106-1）</span>
        <span class="muted" style="font-size: 13px">载入画布仅做本地读取（G24 读取不迁移状态）；发布须到「发布与恢复」</span>
      </div>
      <el-table :data="pageVersions" size="small" row-key="id">
        <el-table-column label="版本" width="80"><template #default="{ row }">V{{ row.revision }}</template></el-table-column>
        <el-table-column label="状态" width="110"><template #default="{ row }"><StatusPill :value="row.state" :label="enumLabel(row.state)" /></template></el-table-column>
        <el-table-column label="组件数" width="90"><template #default="{ row }">{{ Array.isArray(row.layout) ? row.layout.length : 0 }}</template></el-table-column>
        <el-table-column label="基准版本 base_id" min-width="130"><template #default="{ row }"><span class="mono">{{ row.base_id ? str(row, 'base_id').slice(0, 8) + '…' : '首版' }}</span></template></el-table-column>
        <el-table-column label="更新时间" width="170"><template #default="{ row }">{{ formatDateTime(str(row, 'updated_at')) }}</template></el-table-column>
        <el-table-column label="操作" min-width="360">
          <template #default="{ row }">
            <div class="actions-row" style="gap: 6px">
              <el-button size="small" link type="primary" @click="loadVersionIntoCanvas(row)">载入画布</el-button>
              <el-button size="small" link @click="jsonViewRow = row; jsonDrawer = true">JSON</el-button>
              <TransitionActionGroup kind="page_version" :row="row" @trigger="startVersionTransition(row, $event)" />
            </div>
          </template>
        </el-table-column>
      </el-table>
      <EmptyBlock v-if="!pageVersions.length && !loading" description="当前页面暂无已保存装修版本" />
    </div>

    <VersionConflictCard :info="ctx.conflict.value" @close="ctx.conflict.value = null" />

    <el-dialog v-model="transOpen" :title="`页面版本状态操作 · ${transTarget?.opt.label || ''}`" width="480px">
      <VersionConflictCard :info="ctx.conflict.value" @close="ctx.conflict.value = null" />

      <p class="muted" style="font-size: 13px">动作码：<code class="mono">{{ transTarget?.opt.act }}</code>；发布上线统一走「发布与恢复」批次快照。</p>
      <el-form label-position="top" @submit.prevent="submitVersionTransition">
        <el-form-item label="操作原因 / 审核依据（1~500 字）" required>
          <el-input v-model="transReason" type="textarea" :rows="3" maxlength="500" show-word-limit />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="transOpen = false">取消</el-button>
        <el-button type="primary" :disabled="!transReason.trim()" data-test="pv-action-confirm" @click="submitVersionTransition">确认提交</el-button>
      </template>
    </el-dialog>

    <el-drawer v-model="jsonDrawer" title="装修版本 Layout JSON（只读回读）" size="560px">
      <pre class="diff-box mono" style="max-height: 70vh">{{ JSON.stringify(jsonViewRow?.layout || [], null, 2) }}</pre>
    </el-drawer>

    <el-dialog v-model="previewOpen" title="线上已发布快照预览（非本地草稿）" width="760px">
      <p class="muted" style="font-size: 13px">线上快照核对读取服务端当前生效发布批次；未发布的新草稿不会出现在线上快照里。外部预览凭据接口 API-01-014 未挂载，不生成假预览链接。</p>
      <div class="query-bar">
        <el-input v-model="previewHost" placeholder="已验证主域 host（必填）" style="width: 280px" />
        <span class="mono">路径：{{ pagePath }}</span>
        <el-button type="primary" :loading="previewLoading" @click="runOnlinePreview">读取线上快照</el-button>
      </div>
      <ErrorBanner :error="previewError" title="线上快照暂不可读取（域名未验证 / 站点未运行 / 页面尚未发布）" @close="previewError = null" />
      <pre v-if="previewResult" class="diff-box mono" style="max-height: 400px">{{ JSON.stringify(previewResult, null, 2) }}</pre>
    </el-dialog>
  </div>
</template>

<style scoped>
.deco-statusbar {
  display: flex;
  justify-content: space-between;
  align-items: center;
  flex-wrap: wrap;
  gap: 12px;
  padding: 12px 16px;
}
.deco-workbench {
  display: grid;
  grid-template-columns: 248px minmax(0, 1fr) 320px;
  gap: 14px;
  align-items: start;
}
@media (max-width: 1280px) {
  .deco-workbench {
    grid-template-columns: 230px minmax(0, 1fr);
  }
  .deco-right {
    grid-column: 1 / -1;
  }
}
@media (max-width: 900px) {
  .deco-workbench {
    grid-template-columns: 1fr;
  }
}
.deco-left,
.deco-right {
  padding: 14px;
}
.palette {
  display: grid;
  gap: 8px;
}
.palette-item {
  text-align: left;
  border: 1px solid var(--color-border);
  background: #f8faff;
  border-radius: 8px;
  padding: 9px 10px;
  cursor: pointer;
  display: flex;
  flex-direction: column;
  gap: 2px;
}
.palette-item:hover {
  border-color: #1553c7;
}
.palette-item span {
  font-size: 11px;
}
.tree-row {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 8px;
  border: 1px solid var(--color-border);
  border-radius: 6px;
  margin-bottom: 6px;
  cursor: pointer;
  background: #fff;
}
.tree-row.selected {
  border-color: #1553c7;
  background: #eef4ff;
}
.deco-center {
  min-width: 0;
}
.canvas-stage {
  overflow: auto;
  background: #e8edf6;
  border-radius: 10px;
  padding: 20px;
  min-height: 420px;
  display: flex;
  justify-content: center;
  align-items: flex-start;
}
.canvas-frame {
  background: #fff;
  border-radius: 8px;
  box-shadow: 0 8px 24px rgba(8, 22, 47, 0.14);
  overflow: hidden;
  max-width: 100%;
}
.canvas-block-wrap.active {
  outline: 2px solid #1553c7;
  outline-offset: -2px;
}
.mock-nav {
  padding: 12px 20px;
  display: flex;
  justify-content: space-between;
  align-items: center;
}
.empty-canvas {
  padding: 56px 20px;
  text-align: center;
  color: #64748b;
  background: #fff;
}
</style>
