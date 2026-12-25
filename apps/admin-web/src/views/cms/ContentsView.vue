<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { useRoute } from 'vue-router'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import ErrorBanner from '@/components/ErrorBanner.vue'
import ActionButton from '@/components/b2/ActionButton.vue'
import ContractGapAlert from '@/components/b2/ContractGapAlert.vue'
import TransitionActionGroup from '@/components/b2/TransitionActionGroup.vue'
import VersionConflictCard from '@/components/b2/VersionConflictCard.vue'
import { listRecords, cmsB2Api } from '@/lib/apiB2'
import { provideB2Context } from '@/composables/b2Context'
import { PAGE_KIND_OPTIONS, PRICE_MODE_OPTIONS } from '@/lib/b2Catalog'
import { paginate } from '@/lib/collection'
import { containsUnsafeMarkup } from '@/lib/b2Permissions'
import { isDecimalText, cmpDecimal } from '@/lib/decimal'
import { asRow, enumLabel, str, type Row } from '@/lib/b2Types'
import type { TransitionOption } from '@/lib/b2Logic'
import { formatDateTime } from '@/lib/time'

const route = useRoute()
const ctx = provideB2Context()

const contents = ref<Row[]>([])
const versions = ref<Row[]>([])
const models = ref<Row[]>([])
const media = ref<Row[]>([])
const loading = ref(true)
const error = ref<unknown>(null)

const kindFilter = ref('')
const masterStateFilter = ref('')
const keyword = ref('')
const page = ref(1)
const pageSize = ref(20)

const detailOpen = ref(false)
const detailMaster = ref<Row | null>(null)
const viewVersion = ref<Row | null>(null)

const createOpen = ref(false)
const createForm = reactive({
  mode: 'new' as 'new' | 'append',
  content_id: '',
  kind: 'news',
  title: '',
  content: '',
  price_mode: 'negotiable',
  public_price: '',
  anonymized: false,
  seo_title: '',
  seo_description: '',
  media_ids: [] as string[],
})
const createError = ref('')

const transOpen = ref(false)
const transReason = ref('')
const transTarget = ref<{ row: Row; kind: string; opt: TransitionOption } | null>(null)

const versionStatusFilter = ref('')

const filtered = computed(() => {
  const kw = keyword.value.trim().toLowerCase()
  return contents.value.filter((c) => {
    if (kindFilter.value && str(c, 'kind') !== kindFilter.value) return false
    if (masterStateFilter.value && str(c, 'state') !== masterStateFilter.value) return false
    if (kw) {
      const title = latestTitleFor(str(c, 'id'))
      if (!`${str(c, 'code')} ${title} ${str(c, 'kind')}`.toLowerCase().includes(kw)) return false
    }
    return true
  })
})

const paged = computed(() => paginate(filtered.value, page.value, pageSize.value))

const detailVersions = computed(() => {
  if (!detailMaster.value) return []
  const cid = str(detailMaster.value, 'id')
  return versions.value
    .filter((v) => str(v, 'content_id') === cid && (!versionStatusFilter.value || str(v, 'status') === versionStatusFilter.value))
    .sort((a, b) => Number(b.revision || 0) - Number(a.revision || 0))
})

const readyMediaOptions = computed(() => media.value.filter((m) => str(m, 'state') === 'active'))

function latestTitleFor(contentId: string): string {
  const list = versions.value.filter((v) => str(v, 'content_id') === contentId).sort((a, b) => Number(b.revision || 0) - Number(a.revision || 0))
  return list[0] ? str(list[0], 'title') : '（尚无版本标题）'
}

async function loadAll() {
  loading.value = true
  error.value = null
  try {
    await Promise.all([
      ctx.guardedLoad('cms-content', () => listRecords('cms-content'), (r) => (contents.value = r), (e) => (error.value = e)),
      ctx.guardedLoad('cms-content-version', () => listRecords('cms-content-version'), (r) => (versions.value = r)),
      ctx.guardedLoad('cms-model', () => listRecords('cms-model'), (r) => (models.value = r)),
      ctx.guardedLoad('cms-media', () => listRecords('cms-media'), (r) => (media.value = r)),
    ])
  } finally {
    loading.value = false
  }
}

onMounted(() => {
  void loadAll().then(() => {
    const focus = typeof route.query.focus === 'string' ? route.query.focus : ''
    if (focus) {
      const found = contents.value.find((c) => str(c, 'id') === focus)
      if (found) openDetail(found)
    }
  })
})

function openDetail(c: Row) {
  detailMaster.value = c
  detailOpen.value = true
  viewVersion.value = detailVersions.value[0] || null
  if (viewVersion.value === null && versions.value.filter((v) => str(v, 'content_id') === str(c, 'id')).length) {
    viewVersion.value = versions.value.filter((v) => str(v, 'content_id') === str(c, 'id')).sort((a, b) => Number(b.revision || 0) - Number(a.revision || 0))[0]
  }
}

function openCreate(presetContentId = '') {
  Object.assign(createForm, {
    mode: presetContentId ? 'append' : 'new',
    content_id: presetContentId,
    kind: 'news',
    title: '',
    content: '',
    price_mode: 'negotiable',
    public_price: '',
    anonymized: false,
    seo_title: '',
    seo_description: '',
    media_ids: [],
  })
  createError.value = ''
  createOpen.value = true
}

async function submitCreate() {
  createError.value = ''
  if (!createForm.title.trim()) {
    createError.value = '版本标题不能为空（≤200 字）'
    return
  }
  if (createForm.mode === 'append' && !createForm.content_id) {
    createError.value = '追加版本模式必须选择已有内容主档'
    return
  }
  if ((createForm.price_mode === 'public' || createForm.price_mode === 'starting') && createForm.public_price.trim()) {
    if (!isDecimalText(createForm.public_price.trim(), 2) || cmpDecimal(createForm.public_price.trim(), '0') < 0) {
      createError.value = '公开价格须为非负十进制文本且最多两位小数（禁浮点运算）'
      return
    }
  }
  const bodyJson: Row = {
    content: createForm.content,
    fields: {
      price_mode: createForm.price_mode,
      public_price: createForm.price_mode === 'public' || createForm.price_mode === 'starting' ? createForm.public_price.trim() : '',
      anonymized: createForm.anonymized,
      seo_title: createForm.seo_title.trim(),
      seo_description: createForm.seo_description.trim(),
    },
  }
  if (containsUnsafeMarkup(bodyJson)) {
    createError.value = '正文或字段含 <script>、javascript:、vbscript: 或 on* 事件属性，已被前端拦截（服务端也会拒绝 SCRIPT_FORBIDDEN）'
    return
  }
  const body: Parameters<typeof cmsB2Api.createContentVersion>[0] = {
    kind: createForm.kind,
    title: createForm.title.trim(),
    body: bodyJson,
    media_ids: createForm.media_ids,
  }
  if (createForm.mode === 'append') body.content_id = createForm.content_id
  await ctx.runAction('content.createVersion', () => cmsB2Api.createContentVersion(body), {
    successText: '内容版本草稿已编制（draft）。价格模式等按 B2-FE-G06 保存在 body.fields 内，独立列未落库。',
    onSuccess: async (res) => {
      createOpen.value = false
      await loadAll()
      const master = contents.value.find((c) => str(c, 'id') === str(res, 'content_id'))
      if (master) openDetail(master)
    },
  })
}

function startTransition(row: Row, kind: string, opt: TransitionOption) {
  transTarget.value = { row, kind, opt }
  transReason.value = opt.reasonDefault
  transOpen.value = true
}

async function submitTransition() {
  if (!transTarget.value || !transReason.value.trim()) return
  const { row, kind, opt } = transTarget.value
  const slug = kind === 'content' ? 'cms-content' : 'cms-content-version'
  await ctx.runTransition(opt.ruleId, {
  resource: (kind === 'content' ? 'cms-content' : 'cms-content-version'),
  id: str(row, 'id'),
  row: row,
  send: (v: number) => cmsB2Api.cmsAction(slug, str(row, 'id'), opt.act, { reason: transReason.value.trim() }, v),
  onSuccess: async () => {
        transOpen.value = false
        await loadAll()
        if (detailMaster.value) {
          const m = contents.value.find((c) => str(c, 'id') === str(detailMaster.value, 'id'))
          if (m) detailMaster.value = m
        }
      },
})
}

function versionBodyOf(v: Row | null): Row {
  return asRow(v?.body)
}
</script>

<template>
  <div class="page-wrap">
    <PageHeader
      title="内容与模型编排"
      ui-code="UI-01-18"
      description="严格区分内容主档状态（draft/active/archived，SM0108-1）与内容版本审核状态（draft/review/rejected/ready/published，SM0110-1）；内部成本/底价/成交价一律无输入入口"
    >
      <template #breadcrumb>员工 PC 后台 / 官网管理 / 内容与模型编排</template>
      <template #actions>
        <el-button :loading="loading" @click="loadAll">刷新</el-button>
        <el-tooltip content="自定义内容模型写接口 API-01-032 未挂载（B2-FE-G05）" placement="top">
          <span><el-button disabled>新建自定义模型</el-button></span>
        </el-tooltip>
        <ActionButton rule-id="content.createVersion" label="编制内容版本" test-id="create-content-btn" @click="openCreate()" />
      </template>
    </PageHeader>

    <ContractGapAlert :codes="['B2-FE-G05', 'B2-FE-G06', 'B2-FE-G09']" />

    <div class="cms-content-grid">
      <!-- 模型树 -->
      <div class="panel">
        <div class="panel-title" style="font-size: 15px">模型与类型</div>
        <div class="model-list">
          <button type="button" :class="['model-btn', { active: kindFilter === '' }]" @click="kindFilter = ''; page = 1">全部内容（{{ contents.length }}）</button>
          <button v-for="k in ['product', 'solution', 'case', 'news', 'faq', 'download']" :key="k" type="button" :class="['model-btn', { active: kindFilter === k }]" @click="kindFilter = k; page = 1">
            {{ k === 'product' ? '产品内容' : k === 'solution' ? '方案内容' : k === 'case' ? '客户案例' : k === 'news' ? '新闻动态' : k === 'faq' ? 'FAQ/资料' : '下载资料' }}（{{ contents.filter((c) => str(c, 'kind') === k).length }}）
          </button>
        </div>
        <el-divider content-position="left">自定义模型（只读 {{ models.length }}）</el-divider>
        <div v-for="m in models" :key="str(m, 'id')" class="muted" style="font-size: 12px; margin-bottom: 6px">
          {{ str(m, 'name') || str(m, 'code') }} · V{{ m.revision }} · <StatusPill :value="m.enabled" />
        </div>
        <div v-if="!models.length" class="muted" style="font-size: 12px">cms_model 暂无自定义模型记录</div>
      </div>

      <!-- 主档列表 -->
      <div class="panel">
        <div class="query-bar">
          <el-select v-model="masterStateFilter" clearable placeholder="主档状态 SM0108" class="small" style="width: 160px" @change="page = 1">
            <el-option label="draft 草稿主档" value="draft" />
            <el-option label="active 可用主档" value="active" />
            <el-option label="archived 已归档" value="archived" />
          </el-select>
          <el-input v-model="keyword" clearable placeholder="搜索编码或最新版本标题" @input="page = 1" />
        </div>
        <ErrorBanner :error="error" @close="error = null" @retry="loadAll" />

        <el-table v-if="paged.items.length || loading" :data="paged.items" v-loading="loading" row-key="id">
          <el-table-column label="编码" width="150"><template #default="{ row }"><span class="mono">{{ row.code }}</span></template></el-table-column>
          <el-table-column label="最新版本标题" min-width="180"><template #default="{ row }">{{ latestTitleFor(str(row, 'id')) }}</template></el-table-column>
          <el-table-column label="类型" width="100"><template #default="{ row }">{{ row.kind }}</template></el-table-column>
          <el-table-column label="主档状态" width="120"><template #default="{ row }"><StatusPill :value="row.state" :label="enumLabel(row.state)" /></template></el-table-column>
          <el-table-column label="版本数" width="80"><template #default="{ row }">{{ versions.filter((v) => str(v, 'content_id') === str(row, 'id')).length }}</template></el-table-column>
          <el-table-column label="主档操作" min-width="260">
            <template #default="{ row }">
              <div class="actions-row" style="gap: 4px">
                <el-button size="small" link type="primary" @click="openDetail(row)">版本/详情</el-button>
                <TransitionActionGroup kind="content" :row="row" @trigger="startTransition(row, 'content', $event)" />
              </div>
            </template>
          </el-table-column>
        </el-table>
        <EmptyBlock v-else :filter-empty="Boolean(kindFilter || masterStateFilter || keyword)" description="暂无内容主档，点击「编制内容版本」创建首版草稿" :can-create="ctx.canDo('content.createVersion')" create-label="编制内容版本" @clear="kindFilter = ''; masterStateFilter = ''; keyword = ''" @create="openCreate()" />
        <div v-if="filtered.length" class="pager-bar">
          <el-pagination v-model:current-page="page" v-model:page-size="pageSize" :total="filtered.length" :page-sizes="[20, 40, 50]" layout="total, sizes, prev, pager, next" @size-change="page = 1" />
        </div>
      </div>
    </div>

    <!-- 内容详情抽屉 -->
    <el-drawer v-model="detailOpen" :title="`内容版本与编排 · ${str(detailMaster, 'code')}`" size="820px">
      <template v-if="detailMaster">
        <VersionConflictCard :info="ctx.conflict.value" @close="ctx.conflict.value = null" />
        <div class="actions-row" style="margin-bottom: 14px">
          <StatusPill :value="detailMaster.state" :label="`主档：${enumLabel(detailMaster.state)}`" />
          <ActionButton rule-id="content.createVersion" label="基于此主档编制新版本" @click="openCreate(str(detailMaster, 'id'))" />
          <el-select v-model="versionStatusFilter" clearable size="small" placeholder="按版本状态过滤" style="width: 170px">
            <el-option v-for="s in ['draft', 'review', 'rejected', 'ready', 'published']" :key="s" :label="s" :value="s" />
          </el-select>
        </div>

        <el-table :data="detailVersions" size="small" border highlight-current-row row-key="id" @row-click="(r: Row) => (viewVersion = r)">
          <el-table-column label="版本" width="70"><template #default="{ row }">V{{ row.revision }}</template></el-table-column>
          <el-table-column prop="title" label="标题" min-width="160" show-overflow-tooltip />
          <el-table-column label="版本状态" width="110"><template #default="{ row }"><StatusPill :value="row.status" :label="enumLabel(row.status)" /></template></el-table-column>
          <el-table-column label="版本流转" min-width="270">
            <template #default="{ row }">
              <TransitionActionGroup kind="content_version" :row="row" @trigger="startTransition(row, 'content_version', $event)" />
            </template>
          </el-table-column>
        </el-table>

        <div v-if="viewVersion" class="panel" style="margin-top: 16px; background: #fbfcff">
          <div class="panel-title" style="font-size: 15px">V{{ viewVersion.revision }} 正文与字段（真实回读）</div>
          <p style="font-weight: 600">{{ viewVersion.title }}</p>
          <pre style="white-space: pre-wrap; line-height: 1.65; max-height: 240px; overflow: auto; background: #fff; padding: 12px; border-radius: 6px">{{ String(versionBodyOf(viewVersion).content || '') }}</pre>
          <div class="muted" style="font-size: 12px; margin-top: 8px">价格/案例/脱敏字段（存于 body.fields，见 B2-FE-G06）：</div>
          <el-descriptions :column="2" size="small" border style="margin-top: 6px">
            <el-descriptions-item label="价格模式 price_mode">{{ asRow(versionBodyOf(viewVersion).fields).price_mode || '未填' }}</el-descriptions-item>
            <el-descriptions-item label="公开价 public_price">{{ asRow(versionBodyOf(viewVersion).fields).public_price || '不展示/面议' }}</el-descriptions-item>
            <el-descriptions-item label="案例匿名 anonymized">{{ asRow(versionBodyOf(viewVersion).fields).anonymized ? '是（前台须去实名）' : '否' }}</el-descriptions-item>
            <el-descriptions-item label="SEO 标题">{{ asRow(versionBodyOf(viewVersion).fields).seo_title || '—' }}</el-descriptions-item>
          </el-descriptions>
          <div class="muted" style="font-size: 12px; margin-top: 10px">
            关联素材引用数：{{ Array.isArray(viewVersion.media_ids) ? viewVersion.media_ids.length : '见 cms_media_ref' }} · 创建时间 {{ formatDateTime(str(viewVersion, 'created_at')) }}
          </div>
        </div>
      </template>
    </el-drawer>

    <!-- 编制版本弹窗 -->
    <el-dialog v-model="createOpen" title="编制内容版本（API-01-016）" width="680px" style="max-width: calc(100vw - 32px); max-height: 88vh; overflow: auto">
      <div v-if="createError" class="field-error-msg" role="alert" data-test="content-create-error">{{ createError }}</div>
      <el-form label-position="top" style="margin-top: 10px" @submit.prevent="submitCreate">
        <el-form-item label="建档方式">
          <el-radio-group v-model="createForm.mode">
            <el-radio-button value="new">新建内容主档并编 V1</el-radio-button>
            <el-radio-button value="append">已有主档追加新版本</el-radio-button>
          </el-radio-group>
        </el-form-item>
        <el-form-item v-if="createForm.mode === 'append'" label="已有内容主档" required>
          <el-select v-model="createForm.content_id" filterable style="width: 100%" data-test="append-master-select">
            <el-option v-for="c in contents" :key="str(c, 'id')" :value="str(c, 'id')" :label="`${str(c, 'code')} · ${latestTitleFor(str(c, 'id'))}`" />
          </el-select>
        </el-form-item>
        <div style="display: grid; grid-template-columns: 1fr 2fr; gap: 12px">
          <el-form-item label="内容类型 kind" required>
            <el-select v-model="createForm.kind" filterable allow-create style="width: 100%">
              <el-option v-for="k in ['product', 'solution', 'case', 'news', 'faq', 'download', ...PAGE_KIND_OPTIONS.map((p) => p.value)]" :key="k" :label="k" :value="k" />
            </el-select>
          </el-form-item>
          <el-form-item label="版本标题 title（≤200）" required><el-input v-model="createForm.title" maxlength="200" data-test="content-title-input" /></el-form-item>
        </div>
        <el-form-item label="正文内容（存于 body.content，禁脚本与 javascript: 协议）">
          <el-input v-model="createForm.content" type="textarea" :rows="5" maxlength="60000" show-word-limit data-test="content-body-input" placeholder="输入对外公开文案（纯文本/结构化文案）；AI 生成稿必须人工确认后方可提审" />
        </el-form-item>

        <el-divider content-position="left">对外价格与案例公开授权（仅存 body.fields，见缺口说明）</el-divider>
        <div style="display: grid; grid-template-columns: 1fr 1fr; gap: 12px">
          <el-form-item label="价格模式 price_mode">
            <el-select v-model="createForm.price_mode" style="width: 100%">
              <el-option v-for="p in PRICE_MODE_OPTIONS" :key="p.value" :label="p.label" :value="p.value" />
            </el-select>
          </el-form-item>
          <el-form-item label="对外公开价 public_price（十进制字符串）">
            <el-input v-model="createForm.public_price" :disabled="createForm.price_mode !== 'public' && createForm.price_mode !== 'starting'" placeholder="如 19800.00；面议/隐藏不可填" data-test="public-price-input" />
          </el-form-item>
        </div>
        <el-checkbox v-model="createForm.anonymized">案例匿名/脱敏确认（anonymized：公开页隐藏客户实名与信用代码）</el-checkbox>
        <el-alert type="warning" :closable="false" show-icon title="安全边界" description="内部成本、底价、成交价无输入框；关联 CRM 客户/项目不等于公开授权，案例公开须另行取得客户公开授权并在发布前由人工确认。" style="margin: 12px 0" />

        <div style="display: grid; grid-template-columns: 1fr 1fr; gap: 12px">
          <el-form-item label="SEO 标题"><el-input v-model="createForm.seo_title" maxlength="200" /></el-form-item>
          <el-form-item label="SEO 描述"><el-input v-model="createForm.seo_description" maxlength="500" /></el-form-item>
        </div>
        <el-form-item label="关联已登记素材（可选，仅选当前可见 cms_media；无素材时留空，不伪造附件）">
          <el-select v-model="createForm.media_ids" multiple filterable style="width: 100%" placeholder="当前 cms_media 中可选素材（私有附件不可直接转公开封面）">
            <el-option v-for="m in readyMediaOptions" :key="str(m, 'file_id') || str(m, 'id')" :value="str(m, 'id')" :label="str(m, 'name') || str(m, 'id')" />
          </el-select>
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="createOpen = false">取消</el-button>
        <ActionButton rule-id="content.createVersion" label="保存草稿版本" test-id="submit-content-btn" @click="submitCreate" />
      </template>
    </el-dialog>

    <el-dialog v-model="transOpen" :title="`状态流转 · ${transTarget?.opt.label || ''}`" width="480px">
      <VersionConflictCard :info="ctx.conflict.value" @close="ctx.conflict.value = null" />

      <p class="muted" style="font-size: 13px">动作码：<code class="mono">{{ transTarget?.opt.act }}</code></p>
      <el-form label-position="top" @submit.prevent="submitTransition">
        <el-form-item label="操作原因 / 审核依据（1~500 字）" required>
          <el-input v-model="transReason" type="textarea" :rows="3" maxlength="500" show-word-limit data-test="content-trans-reason" />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="transOpen = false">取消</el-button>
        <el-button type="primary" :disabled="!transReason.trim()" data-test="content-trans-submit" @click="submitTransition">确认提交</el-button>
      </template>
    </el-dialog>
  </div>
</template>

<style scoped>
.cms-content-grid {
  display: grid;
  grid-template-columns: 240px minmax(0, 1fr);
  gap: 16px;
  align-items: start;
}
@media (max-width: 1100px) {
  .cms-content-grid {
    grid-template-columns: 1fr;
  }
}
.model-list {
  display: flex;
  flex-direction: column;
  gap: 6px;
}
.model-btn {
  text-align: left;
  border: 1px solid transparent;
  background: #f6f8fc;
  padding: 9px 12px;
  border-radius: 6px;
  cursor: pointer;
  font-size: 13px;
}
.model-btn.active {
  background: #eaf1ff;
  border-color: #1553c7;
  color: #1553c7;
  font-weight: 600;
}
</style>
