<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { useRouter } from 'vue-router'
import { ElMessage } from 'element-plus'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import ErrorBanner from '@/components/ErrorBanner.vue'
import ContractGapAlert from '@/components/b2/ContractGapAlert.vue'
import DecorBlockPreview from '@/components/b2/DecorBlockPreview.vue'
import PublicFormSandbox from '@/components/b2/PublicFormSandbox.vue'
import RecordField from '@/components/b2/RecordField.vue'
import { listRecords, cmsB2Api } from '@/lib/apiB2'
import { provideB2Context } from '@/composables/b2Context'
import { getVisitorSpec, SITE_THEMES, contrastRatioHex, normalizeBlock, gapsForUi, CONTRACT_GAPS } from '@/lib/b2Catalog'
import { computeCampaignWindow } from '@/lib/b2Logic'
import { asRow, str, type Row } from '@/lib/b2Types'
import { formatDateTime, localInputToRfc3339, toLocalInputValue } from '@/lib/time'

const props = defineProps<{ uiCode: string }>()
const router = useRouter()
const ctx = provideB2Context()

const spec = computed(() => getVisitorSpec(props.uiCode))
const gaps = computed(() => {
  const direct = gapsForUi(props.uiCode).filter((g) => g.uiCodes.includes(props.uiCode))
  const specific = CONTRACT_GAPS.filter((g) => g.code === 'B2-FE-G01' && !direct.some((x) => x.code === g.code))
  return [...direct, ...specific]
})

const sites = ref<Row[]>([])
const domains = ref<Row[]>([])
const pages = ref<Row[]>([])
const pageVersions = ref<Row[]>([])
const products = ref<Row[]>([])
const forms = ref<Row[]>([])

const siteId = ref('')
const host = ref('')
const pathInput = ref('')
const terminal = ref<'pc' | 'h5'>('pc')
const themeName = ref('深蓝科技')

const snapshotLoading = ref(false)
const snapshotError = ref<unknown>(null)
const snapshot = ref<Row | null>(null)
const triedAutoSnapshot = ref(false)

// 各页专属交互状态
const selectedCategory = ref('')
const compareIds = ref<string[]>([])
const caseTag = ref('all')
const searchKeyword = ref('')
const campaignStartsLocal = ref('')
const campaignEndsLocal = ref('')
const campaignNowLocal = ref('')
const statusVariant = ref<'maintenance' | 'offline' | 'not_found' | 'unregistered'>('maintenance')
const activeFormId = ref('')
const formSelectOptions = computed(() => forms.value.filter((f) => str(f, 'status') === 'active' || str(f, 'site_id') === siteId.value))

const theme = computed(() => {
  const found = SITE_THEMES.find((t) => t.name === (themeName.value || spec.value.theme))
  return found || SITE_THEMES[0]
})
const heroContrast = computed(() => contrastRatioHex(theme.value.title, theme.value.bg))

const publishedBlocks = computed(() => {
  const raw = Array.isArray(snapshot.value?.blocks) ? (snapshot.value!.blocks as unknown[]) : []
  return raw.map(normalizeBlock).filter((b): b is NonNullable<typeof b> => Boolean(b))
})

const draftBlocks = computed(() => {
  const sitePages = pages.value.filter((p) => str(p, 'site_id') === siteId.value)
  let target = sitePages.find((p) => str(p, 'path') === pathInput.value || str(p, 'kind') === spec.value.pageKind)
  if (!target) target = sitePages[0]
  if (!target) return []
  const pv = pageVersions.value
    .filter((v) => str(v, 'page_id') === str(target, 'id'))
    .sort((a, b) => Number(b.revision || 0) - Number(a.revision || 0))[0]
  if (!pv || !Array.isArray(pv.layout)) return []
  return pv.layout.map(normalizeBlock).filter((b): b is NonNullable<typeof b> => Boolean(b))
})

const activeBlocks = computed(() => (publishedBlocks.value.length ? publishedBlocks.value : draftBlocks.value))
const blockSourceLabel = computed(() =>
  publishedBlocks.value.length ? '线上已发布快照 blocks（服务端 API-01-001 真实返回）' : draftBlocks.value.length ? '本站已保存装修草稿组件（非线上快照，仅供核对）' : '暂无该页可渲染组件',
)

const filteredProducts = computed(() =>
  products.value.filter((p) => !selectedCategory.value || str(p, 'category') === selectedCategory.value),
)
const productCategories = computed(() => Array.from(new Set(products.value.map((p) => str(p, 'category')).filter(Boolean))))

const searchHits = computed(() => {
  const kw = searchKeyword.value.trim().toLowerCase()
  if (!kw) return []
  return publishedBlocks.value.filter((b) => JSON.stringify(b).toLowerCase().includes(kw))
})

const campaignWindowCalc = computed(() => {
  const s = localInputToRfc3339(campaignStartsLocal.value)
  const e = localInputToRfc3339(campaignEndsLocal.value)
  const nowStr = localInputToRfc3339(campaignNowLocal.value) || new Date().toISOString()
  const nowMs = Date.parse(nowStr)
  return computeCampaignWindow(s || null, e || null, Number.isFinite(nowMs) ? nowMs : Date.now())
})

async function loadBase() {
  pathInput.value = spec.value.defaultPath
  themeName.value = spec.value.theme
  snapshot.value = null
  snapshotError.value = null
  triedAutoSnapshot.value = false
  await Promise.all([
    ctx.guardedLoad('cms-site', () => listRecords('cms-site'), (r) => (sites.value = r)),
    ctx.guardedLoad('cms-domain', () => listRecords('cms-domain'), (r) => (domains.value = r)),
    ctx.guardedLoad('cms-page', () => listRecords('cms-page'), (r) => (pages.value = r)),
    ctx.guardedLoad('cms-page-version', () => listRecords('cms-page-version'), (r) => (pageVersions.value = r)),
    ctx.guardedLoad('pr-product', () => listRecords('pr-product'), (r) => (products.value = r)),
    ctx.guardedLoad('cms-form', () => listRecords('cms-form'), (r) => (forms.value = r)),
  ])
  if (!siteId.value && sites.value.length) {
    const act = sites.value.find((s) => str(s, 'status') === 'active') || sites.value[0]
    siteId.value = str(act, 'id')
  }
  autoFillVerifiedDomain()
  const actForm = forms.value.find((f) => str(f, 'status') === 'active' && str(f, 'site_id') === siteId.value) || forms.value.find((f) => str(f, 'status') === 'active')
  if (actForm) activeFormId.value = str(actForm, 'id')

  const now = new Date()
  campaignStartsLocal.value = toLocalInputValue(new Date(now.getTime() - 3600_000))
  campaignEndsLocal.value = toLocalInputValue(new Date(now.getTime() + 7 * 86_400_000))
  campaignNowLocal.value = toLocalInputValue(now)

  if (host.value && !triedAutoSnapshot.value) {
    triedAutoSnapshot.value = true
    await fetchSnapshot(true)
  }
}

function autoFillVerifiedDomain() {
  const verified = domains.value.find((d) => str(d, 'verify_state') === 'verified' && !d.released_at && (!siteId.value || str(d, 'site_id') === siteId.value))
  if (verified) host.value = str(verified, 'host')
}

watch(siteId, () => {
  autoFillVerifiedDomain()
})

watch(() => props.uiCode, () => {
  selectedCategory.value = ''
  compareIds.value = []
  searchKeyword.value = ''
  void loadBase()
})

onMounted(loadBase)

async function fetchSnapshot(quiet = false) {
  if (!host.value.trim()) {
    if (!quiet) ElMessage.warning('请输入已绑定且已验证（verified）的域名 host')
    return
  }
  snapshotLoading.value = true
  snapshotError.value = null
  try {
    snapshot.value = await cmsB2Api.renderPublic(host.value.trim(), pathInput.value.trim() || '/', terminal.value)
    if (!quiet) ElMessage.success('已读取线上生效发布快照')
  } catch (err) {
    snapshot.value = null
    snapshotError.value = err
  } finally {
    snapshotLoading.value = false
  }
}
</script>

<template>
  <div class="page-wrap visitor-spec-page" :data-ui-code="uiCode">
    <PageHeader :title="spec.title" :ui-code="spec.uiCode" :description="spec.subtitle">
      <template #breadcrumb>员工 PC 后台 / 官网管理 / 27 页正式清单核对 / {{ spec.title }}</template>
      <template #actions>
        <el-button size="small" @click="router.push('/cms/page-inventory')">返回 27+13 清单</el-button>
        <el-button v-for="l in spec.staffLinks" :key="l.path + l.label" size="small" link type="primary" @click="router.push(l.path)">{{ l.label }} →</el-button>
      </template>
    </PageHeader>

    <el-alert
      type="info"
      :closable="false"
      show-icon
      title="PC 后台内正式页面编号覆盖与快照核对视图（不替代 Nuxt 公开 SSR 前台交付）"
      description="模块 01 正式清单共 27 页，其中访客端 12 页（UI-01-01~12）的公开 SSR 页面属官网前台 Nuxt 独立任务；本工作区只改 apps/admin-web。本视图提供逐编号的正式交互规格、真实已发布快照（API-01-001）与草稿组件预览，以及本页可用的真实接口沙盒核对。"
    />

    <el-card shadow="never">
      <el-collapse>
        <el-collapse-item :title="`关联契约缺口 / 跨端边界说明（${gaps.length} 项）`" name="g">
          <div v-for="g in gaps" :key="g.code" style="padding: 6px 0; border-top: 1px dashed #eee">
            <strong class="mono">{{ g.code }}</strong> <el-tag size="small" style="margin: 0 6px">{{ g.level }}</el-tag><strong>{{ g.title }}</strong>
            <div style="font-size: 12px; color: #475569; margin-top: 4px">{{ g.handling }}</div>
          </div>
        </el-collapse-item>
      </el-collapse>
    </el-card>

    <!-- 控制条 -->
    <div class="panel query-bar" style="margin-bottom: 0">
      <el-select v-model="siteId" placeholder="选择站点上下文" style="width: 220px">
        <el-option v-for="s in sites" :key="str(s, 'id')" :value="str(s, 'id')" :label="str(s, 'name')" />
      </el-select>
      <el-input v-model="host" placeholder="已验证域名 host（自动带出首个 verified 域）" style="width: 250px" data-test="visitor-host-input" />
      <el-input v-model="pathInput" placeholder="访问路径" style="width: 170px" />
      <el-radio-group v-model="terminal" size="small">
        <el-radio-button value="pc">PC</el-radio-button>
        <el-radio-button value="h5">H5</el-radio-button>
      </el-radio-group>
      <el-button type="primary" :loading="snapshotLoading" data-test="visitor-fetch-snapshot" @click="fetchSnapshot()">读取已发布快照</el-button>
      <el-tag size="small" :type="publishedBlocks.length ? 'success' : 'info'">{{ blockSourceLabel }}</el-tag>
    </div>

    <ErrorBanner v-if="snapshotError && !publishedBlocks.length" :error="snapshotError" title="线上快照未返回（下方展示草稿预览或状态页预览供核对）" @close="snapshotError = null" />

    <div class="visitor-grid">
      <!-- 左侧差异化页面预览 -->
      <div class="panel preview-stage-panel">
        <div class="panel-title" style="font-size: 15px">
          <span>页面视觉预览 · {{ terminal === 'pc' ? 'PC 宽屏' : 'H5 移动端 375px' }} · 主题「{{ theme.name }}」</span>
          <span class="muted" style="font-size: 12px">文字/背景对比度 {{ heroContrast.toFixed(2) }}:1</span>
        </div>

        <!-- 维护/不可用页专属：未登记域名不展示任何品牌 -->
        <div v-if="spec.feature === 'statusPage'" class="status-variant-bar actions-row" style="margin-bottom: 12px">
          <el-radio-group v-model="statusVariant" size="small" data-test="status-variant-group">
            <el-radio-button value="maintenance">站点维护中</el-radio-button>
            <el-radio-button value="offline">页面下架/调整</el-radio-button>
            <el-radio-button value="not_found">404 不存在</el-radio-button>
            <el-radio-button value="unregistered">未登记域名</el-radio-button>
          </el-radio-group>
        </div>

        <div class="visitor-canvas" :class="{ mobile: terminal === 'h5' }" :style="{ background: theme.bg, color: theme.text }">
          <!-- 未登记域名：严禁回落其他站品牌 -->
          <div v-if="spec.feature === 'statusPage' && statusVariant === 'unregistered'" class="unregistered-box" data-test="unregistered-domain-box">
            <h3>无法识别站点域名</h3>
            <p>未绑定或未核准的域名不回落默认站，也不展示任何其他站点品牌、页面与表单。</p>
          </div>

          <template v-else>
            <header class="v-header">
              <strong class="v-brand">{{ str(sites.find((s) => str(s, 'id') === siteId) || {}, 'name') || '品牌官网' }}</strong>
              <nav class="v-nav" aria-label="预览导航">
                <span v-for="n in spec.nav" :key="n" class="v-nav-item">{{ n }}</span>
              </nav>
            </header>

            <!-- 状态页主体：维护/下架/404 均无表单提交按钮 -->
            <div v-if="spec.feature === 'statusPage'" class="status-card" data-test="status-state-card">
              <div class="status-code-badge">{{ statusVariant === 'not_found' ? '404' : statusVariant === 'maintenance' ? '503' : '410' }}</div>
              <h2 :style="{ color: theme.title }">
                {{ statusVariant === 'maintenance' ? '站点维护中，请稍后再访问' : statusVariant === 'offline' ? '页面已调整或下架' : '抱歉，您访问的页面不存在' }}
              </h2>
              <p style="max-width: 540px; line-height: 1.7">
                {{ statusVariant === 'maintenance' ? '系统正在进行例行维护。维护期间已关闭所有表单提交与预约写入。' : '您可以通过下方公开联系方式与我们联系，或返回首页继续浏览已发布内容。' }}
              </p>
              <div style="margin: 12px 0; padding: 10px 14px; background: rgba(255,255,255,0.1); border-radius: 6px; display: inline-block">
                公开服务热线：<RecordField field="phone" :value="asRow(sites.find((s) => str(s, 'id') === siteId)?.contacts).phone" />
              </div>
              <div><span class="v-cta" :style="{ background: theme.accent, color: '#08162F' }">返回首页</span></div>
            </div>

            <!-- 其余 11 页主体 -->
            <template v-else>
              <section class="v-hero" :style="{ textAlign: terminal === 'h5' ? 'left' : 'center' }">
                <div class="v-eyebrow mono">{{ spec.uiCode }} · {{ spec.pageKind }}</div>
                <h2 :style="{ color: theme.title, fontSize: terminal === 'h5' ? '24px' : '30px', lineHeight: 1.25, margin: '8px 0 12px' }">{{ spec.heroTitle }}</h2>
                <p style="margin: 0 auto 16px; max-width: 680px; opacity: 0.92">{{ spec.heroSubtitle }}</p>
              </section>

              <!-- 真实快照 blocks 优先 -->
              <div v-if="activeBlocks.length" class="published-block-wrap" :data-test="publishedBlocks.length ? 'published-snapshot-blocks' : 'draft-preview-blocks'">
                <div class="muted" style="font-size: 12px; margin-bottom: 6px; color: inherit; opacity: 0.85">{{ blockSourceLabel }}</div>
                <DecorBlockPreview v-for="(b, i) in activeBlocks" :key="i" :block="b" :theme="theme" :compact="terminal === 'h5'" />
              </div>

              <!-- 各页特色交互模块 -->
              <!-- 产品目录与版本对比 -->
              <div v-if="spec.feature === 'products'" class="v-white-box" data-test="product-compare-box">
                <div class="actions-row" style="margin-bottom: 10px">
                  <el-button size="small" :type="selectedCategory === '' ? 'primary' : 'default'" @click="selectedCategory = ''">全部分类</el-button>
                  <el-button v-for="c in productCategories" :key="c" size="small" :type="selectedCategory === c ? 'primary' : 'default'" @click="selectedCategory = c">{{ c }}</el-button>
                </div>
                <el-checkbox-group v-model="compareIds">
                  <div class="p-card-grid">
                    <div v-for="p in filteredProducts" :key="str(p, 'id')" class="p-card">
                      <el-checkbox :value="str(p, 'id')"><strong>{{ p.name }}</strong></el-checkbox>
                      <div class="mono muted" style="font-size: 12px">{{ p.code }} · {{ p.category }}</div>
                      <div style="margin-top: 8px; color: #1553C7; font-weight: 600">咨询获取方案（price_mode=negotiable 演示）</div>
                    </div>
                  </div>
                </el-checkbox-group>
                <div v-if="compareIds.length" class="diff-box" style="margin-top: 12px">
                  <strong>版本对比预览（首列固定，已勾选 {{ compareIds.length }} 项）</strong>
                  <div style="overflow-x: auto; margin-top: 6px">
                    <table style="border-collapse: collapse; min-width: 420px; font-size: 13px">
                      <tr><th style="text-align: left; padding: 6px; background: #f1f5fb">对比项</th><th v-for="id in compareIds" :key="id" style="padding: 6px; background: #f1f5fb">{{ str(products.find((x) => str(x, 'id') === id) || {}, 'name') }}</th></tr>
                      <tr><td style="padding: 6px; font-weight: 600">价格模式</td><td v-for="id in compareIds" :key="id" style="padding: 6px">面议咨询（对客不展示底价/成本）</td></tr>
                    </table>
                  </div>
                </div>
              </div>

              <!-- 方案案例筛选 -->
              <div v-if="spec.feature === 'cases'" class="v-white-box">
                <div class="actions-row" style="margin-bottom: 10px">
                  <el-radio-group v-model="caseTag" size="small">
                    <el-radio-button value="all">全部行业</el-radio-button>
                    <el-radio-button value="制造">智能制造</el-radio-button>
                    <el-radio-button value="软件">软件服务</el-radio-button>
                  </el-radio-group>
                </div>
                <div class="p-card-grid">
                  <div v-for="t in (caseTag === 'all' ? ['智能制造方案', '软件技术服务案例'] : [caseTag + '行业实践方案'])" :key="t" class="p-card">
                    <div class="cover-box">16:9 公开封面</div>
                    <strong style="display: block; margin-top: 8px">{{ t }}</strong>
                    <div class="muted" style="font-size: 12px">匿名展示模式：不显示客户实名、信用代码与内部代号</div>
                  </div>
                </div>
              </div>

              <!-- 站内搜索（基于已读取公开快照本地匹配，明确标注 API-01-002 未挂载） -->
              <div v-if="spec.feature === 'search'" class="v-white-box">
                <div class="actions-row">
                  <el-input v-model="searchKeyword" placeholder="输入关键词在已读取的公开快照 blocks 中本地匹配（非伪造 API-01-002）" clearable data-test="visitor-search-input" style="max-width: 480px" />
                  <el-tag size="small" type="warning">公开搜索 API-01-002 未挂载</el-tag>
                </div>
                <div v-if="searchKeyword.trim() && searchHits.length" style="margin-top: 12px">
                  <div v-for="(h, i) in searchHits" :key="i" style="padding: 8px; border-bottom: 1px solid #eee">
                    <strong>{{ h.component }} 区块匹配</strong>
                    <p style="margin: 4px 0; font-size: 13px">{{ h.props.title || h.props.text || '' }}</p>
                  </div>
                </div>
                <EmptyBlock v-else-if="searchKeyword.trim()" description="零结果：未在当前已读取的公开快照中命中（草稿/私密/跨站内容不参与检索）" />
              </div>

              <!-- 推广窗口计算 -->
              <div v-if="spec.feature === 'campaign'" class="v-white-box">
                <div class="actions-row" style="margin-bottom: 10px">
                  <StatusPill :value="campaignWindowCalc.code" :label="campaignWindowCalc.label" />
                  <strong>{{ campaignWindowCalc.collectsForm ? '投放期内：允许渲染可提交表单' : '非投放期：停止表单收集，仅显示活动说明与常规联系入口' }}</strong>
                </div>
                <div class="actions-row">
                  <el-date-picker v-model="campaignStartsLocal" type="datetime" value-format="YYYY-MM-DDTHH:mm" placeholder="活动开始" style="width: 200px" />
                  <el-date-picker v-model="campaignEndsLocal" type="datetime" value-format="YYYY-MM-DDTHH:mm" placeholder="活动结束" style="width: 200px" />
                  <el-date-picker v-model="campaignNowLocal" type="datetime" value-format="YYYY-MM-DDTHH:mm" placeholder="演算业务时刻" style="width: 200px" />
                </div>
                <div v-if="!campaignWindowCalc.collectsForm" style="margin-top: 10px; color: #b45309; font-size: 13px">按 SM0117-1 派生窗口规则，此处已隐藏可提交表单（前端隐藏 + 服务端同样拒绝）。</div>
              </div>

              <!-- 真实表单沙盒 -->
              <div v-if="spec.feature === 'form'" class="v-white-box">
                <el-form label-position="top" size="small" @submit.prevent>
                  <el-form-item label="选择真实表单版本（建议选 active 启用版本）">
                    <el-select v-model="activeFormId" filterable style="width: 100%" data-test="ui01-10-form-select">
                      <el-option v-for="f in formSelectOptions" :key="str(f, 'id')" :value="str(f, 'id')" :label="`${f.title}（${f.code} V${f.revision} · ${f.status}）`" />
                    </el-select>
                  </el-form-item>
                </el-form>
                <PublicFormSandbox v-if="activeFormId" :key="activeFormId" :form-id="activeFormId" :site-id="siteId" :public-host="host" />
                <EmptyBlock v-else description="暂无可选表单，请先在「获客表单与咨询记录」创建并启用表单" />
              </div>

              <!-- AI 降级 -->
              <div v-if="spec.feature === 'chat'" class="v-white-box" data-test="ai-degraded-box">
                <div class="actions-row" style="margin-bottom: 8px">
                  <StatusPill value="human" label="人工/留言模式" />
                  <el-tag type="info" size="small">AI 自动应答未启用（B5）</el-tag>
                </div>
                <p style="font-size: 13px; margin: 6px 0">您好，当前为人工咨询与离线留言服务。您可提交联系表单留下需求，顾问将在工作时间跟进；此处不会生成任何伪造的智能客服回复气泡。</p>
                <el-button type="primary" size="small" @click="router.push('/cms/visitor-pages/ui-01-10')">前往在线咨询与预约表单</el-button>
              </div>

              <!-- 通用规格章节卡 -->
              <div v-if="!['form', 'statusPage'].includes(spec.feature)" class="v-sections">
                <div v-for="sec in spec.sections" :key="sec.heading" class="v-section-card">
                  <h3 :style="{ color: theme.title, margin: '0 0 8px', fontSize: '17px' }">{{ sec.heading }}</h3>
                  <ul style="margin: 0; padding-left: 18px; line-height: 1.8; font-size: 13px">
                    <li v-for="it in sec.items" :key="it">{{ it }}</li>
                  </ul>
                </div>
              </div>
            </template>
          </template>
        </div>
      </div>

      <!-- 右侧验收要点与接口清单 -->
      <div class="side-spec">
        <div class="panel">
          <div class="panel-title" style="font-size: 15px">正式交互与验收硬要点（{{ spec.checks.length }}）</div>
          <ul style="margin: 0; padding-left: 20px; line-height: 1.8; font-size: 13px">
            <li v-for="c in spec.checks" :key="c">{{ c }}</li>
          </ul>
        </div>

        <div class="panel">
          <div class="panel-title" style="font-size: 15px">本页接口依赖状态</div>
          <div v-for="a in spec.apis" :key="a.code" style="padding: 8px 0; border-top: 1px solid #eef2f7">
            <div class="actions-row" style="justify-content: space-between">
              <strong class="mono" style="font-size: 12px">{{ a.code }}</strong>
              <el-tag size="small" :type="a.state === 'backend-ready' ? 'success' : a.state === 'deferred' ? 'warning' : 'info'">
                {{ a.state === 'backend-ready' ? '后端已挂载' : a.state === 'deferred' ? '未挂载/顺延' : 'Nuxt 前台侧' }}
              </el-tag>
            </div>
            <div style="font-size: 12px; margin-top: 3px">{{ a.label }}</div>
            <div class="muted" style="font-size: 11px">{{ a.note }}</div>
          </div>
        </div>

        <div v-if="snapshot" class="panel">
          <div class="panel-title" style="font-size: 14px">真实快照元信息</div>
          <div class="mono" style="font-size: 12px">release_id：{{ snapshot.release_id }}</div>
          <div style="font-size: 13px; margin-top: 4px">标题：{{ snapshot.title }}</div>
          <div class="muted" style="font-size: 12px">SEO：{{ JSON.stringify(snapshot.seo) }}</div>
          <div v-if="snapshot.fetched_at" class="muted">{{ formatDateTime(String(snapshot.fetched_at)) }}</div>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.visitor-grid {
  display: grid;
  grid-template-columns: minmax(0, 1fr) 330px;
  gap: 16px;
  align-items: start;
}
@media (max-width: 1250px) {
  .visitor-grid {
    grid-template-columns: 1fr;
  }
}
.visitor-canvas {
  border-radius: 10px;
  overflow: hidden;
  border: 1px solid rgba(100, 116, 139, 0.3);
  max-width: 100%;
}
.visitor-canvas.mobile {
  max-width: 375px;
  margin: 0 auto;
}
.v-header {
  padding: 12px 20px;
  border-bottom: 1px solid rgba(255, 255, 255, 0.12);
  display: flex;
  justify-content: space-between;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
}
.v-brand {
  font-size: 15px;
}
.v-nav {
  display: flex;
  gap: 14px;
  flex-wrap: wrap;
  font-size: 12px;
}
.v-nav-item {
  border-bottom: 2px solid transparent;
  padding-bottom: 2px;
}
.v-hero {
  padding: 26px 22px 16px;
}
.v-eyebrow {
  font-size: 11px;
  opacity: 0.7;
}
.v-white-box {
  background: #fff;
  color: #17253d;
  margin: 14px 20px;
  padding: 16px;
  border-radius: 8px;
}
.v-sections {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(260px, 1fr));
  gap: 12px;
  padding: 4px 20px 22px;
}
.v-section-card {
  background: rgba(255, 255, 255, 0.06);
  border: 1px solid rgba(255, 255, 255, 0.1);
  border-radius: 8px;
  padding: 14px 16px;
}
.status-card {
  padding: 36px 24px;
  text-align: center;
}
.status-code-badge {
  font-size: 40px;
  font-weight: 700;
  opacity: 0.85;
}
.v-cta {
  display: inline-block;
  padding: 8px 20px;
  border-radius: 6px;
  font-weight: 600;
  margin-top: 8px;
}
.unregistered-box {
  padding: 40px 24px;
  background: #1e293b;
  color: #f8fafc;
}
.side-spec {
  display: flex;
  flex-direction: column;
  gap: 12px;
}
.p-card-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(180px, 1fr));
  gap: 10px;
}
.p-card {
  border: 1px solid #e2e8f0;
  border-radius: 8px;
  padding: 12px;
}
.cover-box {
  aspect-ratio: 16 / 9;
  background: #eef4ff;
  border-radius: 6px;
  display: flex;
  align-items: center;
  justify-content: center;
  color: #64748b;
  font-size: 12px;
}
</style>
